//! Sign-in through an LDAP directory (OpenLDAP, lldap, FreeIPA, Authentik, Active Directory).
//!
//! People use the ordinary sign-in form, so every client works unchanged: `AuthService` first
//! checks MBL's own password and then asks here. MBL finds the person in the directory (with a
//! service account and a filter, or with a DN template), signs in to the directory as that
//! person to check the password, reads their groups, and finds the MBL account: one tied to
//! the entry, one with the same confirmed email (when allowed) or a new one (when allowed).
//!
//! An account tied to the directory is checked against the directory only. Other accounts keep
//! their MBL password, work when the directory is down, and are never taken over by someone
//! who happens to have the same name there.

mod ber;
mod client;
mod names;

use std::time::Duration;

use mbl_core::time::now_ms;
use mbl_core::{Actor, Error, LibraryId, Result, UserId};
use mbl_db::Db;
use mbl_db::repo::ldap::{LdapEntry, LdapIdentity};
use mbl_db::repo::settings::SettingsRepo;
use mbl_db::repo::users::{NewUser, User, UsersRepo};
use mbl_db::repo::{access, email, ldap as repo, oidc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use crate::oidc::{clean_list, local_host, username_from};
use crate::users::{AdminChange, follow_admin_groups};
use client::{Address, Connection, Entry, Failure, Scope, Security};

const SETTINGS_KEY: &str = "ldap";
const SECRET_SET: &str = "<set>";
/// The longest a whole check may take, however many steps and connections it has. MBL's
/// Android apps stop waiting after 8 seconds, and the check of MBL's own password comes on top.
const TOTAL_TIMEOUT: Duration = Duration::from_secs(5);
/// Attributes that name an entry for good, also when it is renamed or moved.
const ID_ATTRIBUTES: [&str; 4] = ["entryUUID", "objectGUID", "ipaUniqueID", "nsUniqueId"];
const MAX_GROUPS: usize = 1000;

/// The directory, as administrators set it up.
#[derive(Clone, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct LdapSettings {
    pub enabled: bool,
    /// `ldaps://host[:port]` or `ldap://host[:port]`. Without encryption only on the home
    /// network.
    pub url: String,
    /// Encrypt an `ldap://` connection with StartTLS.
    pub start_tls: bool,
    /// PEM of the certificate authority that signed the server's certificate. When set, only
    /// it is trusted; empty means the system's.
    pub ca_certificate: String,
    /// The service account that looks people up; empty searches without signing in.
    pub bind_dn: String,
    /// Never returned: `<set>` when one is stored. Send `<set>` back to keep it.
    pub bind_password: Option<String>,
    /// Where people are searched.
    pub base_dn: String,
    /// Finds one person, for example `(uid={username})`.
    pub user_filter: String,
    /// Used instead of the service account and the filter when not empty, for example
    /// `uid={username},ou=people,dc=example,dc=com`.
    pub dn_template: String,
    pub username_attribute: String,
    pub display_name_attribute: String,
    pub email_attribute: String,
    /// The attribute on the person that lists their groups.
    pub group_attribute: String,
    /// Finds the person's groups when the person's entry does not list them, for example
    /// `(member={dn})` or `(memberUid={username})`.
    pub group_filter: String,
    /// Where groups are searched; empty means `baseDn`.
    pub group_base_dn: String,
    /// When not empty, only members of one of these groups may sign in: a group's name or its
    /// full DN.
    pub allowed_groups: Vec<String>,
    /// When not empty, members of these groups are administrators and other directory accounts
    /// are not.
    pub admin_groups: Vec<String>,
    /// Make an MBL account the first time someone signs in.
    pub auto_create: bool,
    /// Tie the MBL account with the same confirmed email to the person. Never an
    /// administrator's account.
    pub link_by_email: bool,
    /// Libraries new accounts may see; empty means all.
    pub library_ids: Vec<LibraryId>,
    /// MBL accounts tied to the directory (read only).
    pub linked_accounts: i64,
}

impl Default for LdapSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            url: String::new(),
            start_tls: false,
            ca_certificate: String::new(),
            bind_dn: String::new(),
            bind_password: None,
            base_dn: String::new(),
            user_filter: "(uid={username})".into(),
            dn_template: String::new(),
            username_attribute: "uid".into(),
            display_name_attribute: "cn".into(),
            email_attribute: "mail".into(),
            group_attribute: "memberOf".into(),
            group_filter: String::new(),
            group_base_dn: String::new(),
            allowed_groups: vec![],
            admin_groups: vec![],
            auto_create: false,
            link_by_email: false,
            library_ids: vec![],
            linked_accounts: 0,
        }
    }
}

impl std::fmt::Debug for LdapSettings {
    /// Leaves out the service account's password.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LdapSettings")
            .field("enabled", &self.enabled)
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// Why a sign-in or a test did not work.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LdapProblem {
    /// No connection to the address.
    Connect,
    Timeout,
    /// The server's certificate is not accepted.
    Certificate,
    /// The connection could not be encrypted.
    Encryption,
    /// Something else than an LDAP server answered.
    Protocol,
    /// The service account's DN or password was refused.
    ServiceAccount,
    /// The search was refused, or the base DN does not exist.
    Search,
    UserNotFound,
    /// The filter matches more than one entry.
    SeveralUsers,
    /// The directory refused the person's password.
    Password,
    NotAllowed,
    /// Nobody in MBL is tied to the person, and new accounts are off.
    NoAccount,
    /// An MBL account that is not tied to the directory has the name.
    NameTaken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Problem {
    kind: LdapProblem,
    detail: String,
}

type Checked<T> = std::result::Result<T, Problem>;

fn problem<T>(kind: LdapProblem, detail: impl Into<String>) -> Checked<T> {
    Err(Problem { kind, detail: detail.into() })
}

impl Problem {
    /// For the administrator, in words.
    fn message(&self) -> String {
        use LdapProblem as P;
        let text = match self.kind {
            P::Connect => "MBL could not connect to the directory",
            P::Timeout => "The directory did not answer in time",
            P::Certificate => "The directory's certificate was not accepted",
            P::Encryption => "The connection to the directory could not be encrypted",
            P::Protocol => "The directory's answer could not be read",
            P::ServiceAccount => "The directory refused the service account",
            P::Search => "The directory refused the search",
            P::UserNotFound => "Nobody in the directory has that user name",
            P::SeveralUsers => "Several entries in the directory match that user name",
            P::Password => "The directory refused the password",
            P::NotAllowed => "The person is in none of the allowed groups",
            P::NoAccount => "No MBL account is tied to that person",
            P::NameTaken => "An MBL account of its own already has that name",
        };
        if self.detail.is_empty() { text.into() } else { format!("{text} ({})", self.detail) }
    }

    /// The directory itself did not work, whoever tries to sign in.
    fn is_outage(&self) -> bool {
        use LdapProblem as P;
        matches!(
            self.kind,
            P::Connect
                | P::Timeout
                | P::Certificate
                | P::Encryption
                | P::Protocol
                | P::ServiceAccount
                | P::Search
        )
    }
}

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        let kind = match &failure {
            Failure::Connect(_) => LdapProblem::Connect,
            Failure::Timeout => LdapProblem::Timeout,
            Failure::Certificate(_) => LdapProblem::Certificate,
            Failure::Tls(_) => LdapProblem::Encryption,
            Failure::Protocol => LdapProblem::Protocol,
            Failure::Refused { .. } => LdapProblem::Search,
        };
        let detail = match failure {
            Failure::Connect(d) | Failure::Certificate(d) | Failure::Tls(d) => d,
            Failure::Timeout | Failure::Protocol => String::new(),
            refused @ Failure::Refused { .. } => refused.to_string(),
        };
        Self { kind, detail }
    }
}

/// Database trouble while looking for the account.
impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        Self { kind: LdapProblem::NoAccount, detail: error.to_string() }
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TestLdapRequest {
    /// The settings to try; they need not be saved.
    pub settings: LdapSettings,
    /// Look this person up too.
    #[serde(default)]
    pub username: Option<String>,
    /// Check this password for the person; it is not stored.
    #[serde(default)]
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LdapTestResult {
    /// What stops the sign-in; absent when everything tried worked.
    pub problem: Option<LdapProblem>,
    /// Technical detail about the problem, such as the directory's own message.
    pub detail: String,
    pub person: Option<LdapTestPerson>,
}

/// The person a test found.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LdapTestPerson {
    pub dn: String,
    pub username: String,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub groups: Vec<String>,
    /// Whether the password was tried (and right, when there is no problem).
    pub password_checked: bool,
    /// A member of an administrator group.
    pub admin: bool,
    /// The MBL account the person signs in to.
    pub account: Option<String>,
    /// That account does not exist yet and would be made.
    pub new_account: bool,
}

/// An MBL account tied to the directory.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LdapAccount {
    pub user_id: UserId,
    /// The user name in MBL.
    pub username: String,
    pub directory_name: String,
    pub dn: String,
    pub last_login_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkLdapAccountRequest {
    /// The person's user name in the directory.
    pub directory_name: String,
}

/// What the directory says about a person.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Person {
    entry: LdapEntry,
    /// The entry's name as a subject, for accounts tied before a stable id was readable.
    dn_subject: String,
    display_name: Option<String>,
    email: Option<String>,
    groups: Vec<String>,
}

impl Person {
    fn is(&self, tied: &LdapEntry) -> bool {
        tied.subject == self.entry.subject || tied.subject == self.dn_subject
    }

    fn in_any(&self, wanted: &[String]) -> bool {
        self.groups.iter().any(|g| wanted.iter().any(|w| names::same_group(g, w)))
    }
}

/// The MBL account a person signs in to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Found {
    Tied(UserId),
    ByEmail(UserId),
    New { username: String },
}

/// Why the sign-in form refuses, as far as it may be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignInRefused {
    /// Wrong name or password; nothing more is said.
    Credentials,
    /// The password was right, but the person is in none of the allowed groups.
    NotAllowed,
    /// The password was right, but there is no MBL account for the person.
    NoAccount,
    /// The directory does not work. Said for every name, so it tells nothing about one.
    Unavailable,
}

impl SignInRefused {
    /// The key clients may explain (`x-mbl-login-reason`).
    pub(crate) fn reason(self) -> Option<&'static str> {
        match self {
            Self::Credentials => None,
            Self::NotAllowed => Some("directory_not_allowed"),
            Self::NoAccount => Some("directory_no_account"),
            Self::Unavailable => Some("directory_unavailable"),
        }
    }
}

fn invalid<T>(text: impl Into<String>) -> Result<T> {
    Err(Error::Validation(text.into()))
}

/// Reads the address and refuses an unencrypted one outside the home network.
fn address(settings: &LdapSettings) -> Result<Address> {
    const SHAPE: &str =
        "the address must look like ldaps://ldap.example.com or ldap://192.168.1.10";
    let url =
        reqwest::Url::parse(settings.url.trim()).map_err(|_| Error::Validation(SHAPE.into()))?;
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let host = host.trim_start_matches('[').trim_end_matches(']').to_owned();
    let (port, security) = match url.scheme() {
        "ldaps" => (636, Security::Tls),
        "ldap" if settings.start_tls => (389, Security::StartTls),
        "ldap" => (389, Security::None),
        _ => return invalid(SHAPE),
    };
    let is_ip = host.parse::<std::net::IpAddr>().is_ok();
    if host.is_empty()
        || !(is_ip || host.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/")
    {
        return invalid(SHAPE);
    }
    // A name without a dot (a container's name) cannot be out on the internet.
    let at_home = local_host(&host) || (!is_ip && !host.contains('.'));
    if security == Security::None && !at_home {
        return invalid(
            "passwords would cross the internet unencrypted: use ldaps:// or StartTLS \
             (plain ldap:// only for a server on the home network)",
        );
    }
    Ok(Address { host, port: url.port().unwrap_or(port), security })
}

fn attribute(raw: &str, what: &str, required: bool) -> Result<String> {
    let name = raw.trim();
    if (name.is_empty() && !required) || names::is_attribute(name) {
        return Ok(name.into());
    }
    invalid(format!("{what} must be an attribute name like uid"))
}

fn dn(raw: &str, what: &str) -> Result<String> {
    let dn = raw.trim();
    if dn.is_empty() || (dn.len() <= 1000 && names::parse_dn(dn).is_some()) {
        return Ok(dn.into());
    }
    invalid(format!("{what} must look like ou=people,dc=example,dc=com"))
}

/// Checks and cleans settings; `stored` gives the password behind `<set>`.
fn validated(mut s: LdapSettings, stored: &LdapSettings) -> Result<LdapSettings> {
    let new_address = address(&s)?;
    s.url = s.url.trim().trim_end_matches('/').into();
    s.start_tls = new_address.security == Security::StartTls;
    s.ca_certificate = s.ca_certificate.trim().into();
    if !s.ca_certificate.is_empty() {
        if s.ca_certificate.len() > 64 * 1024 || s.ca_certificate.contains("PRIVATE KEY") {
            return invalid("paste only the CA certificate, not a private key");
        }
        client::read_pem(&s.ca_certificate).map_err(Error::Validation)?;
    }
    s.base_dn = dn(&s.base_dn, "the base DN")?;
    s.group_base_dn = dn(&s.group_base_dn, "the base DN for groups")?;
    s.dn_template = s.dn_template.trim().into();
    s.user_filter = s.user_filter.trim().into();
    s.group_filter = s.group_filter.trim().into();
    if s.user_filter.len() > 1000 || s.group_filter.len() > 1000 {
        return invalid("a filter can be at most 1000 characters");
    }
    if s.dn_template.is_empty() {
        if s.base_dn.is_empty() {
            return invalid("the base DN is required, for example dc=example,dc=com");
        }
        if !s.user_filter.contains(names::USERNAME) {
            return invalid("the user filter must contain {username}");
        }
        names::filter(&fill(&s.user_filter, "x", "dc=x")).map_err(Error::Validation)?;
        s.bind_dn = s.bind_dn.trim().into();
        if s.bind_dn.len() > 1000 {
            return invalid("the service account's DN is too long");
        }
        s.bind_password = match s.bind_password.as_deref() {
            Some(SECRET_SET) => {
                // A stored password only goes to the server it was typed for.
                if stored.bind_password.is_some() && address(stored).ok() != Some(new_address) {
                    return invalid(
                        "type the service account's password again when the address changes",
                    );
                }
                stored.bind_password.clone()
            }
            Some("") | None => None,
            Some(secret) if secret.len() <= 1000 => Some(secret.into()),
            Some(_) => return invalid("the service account's password is too long"),
        };
        if s.bind_dn.is_empty() {
            s.bind_password = None;
        } else if s.bind_password.is_none() {
            return invalid("the service account needs a password");
        }
    } else {
        s.bind_dn = String::new();
        s.bind_password = None;
        if !s.dn_template.contains(names::USERNAME) {
            return invalid("the DN template must contain {username}");
        }
        dn(&s.dn_template.replace(names::USERNAME, "x"), "the DN template")?;
    }
    if !s.group_filter.is_empty() {
        if !s.group_filter.contains(names::USERNAME) && !s.group_filter.contains(names::DN) {
            return invalid("the group filter must contain {dn} or {username}");
        }
        names::filter(&fill(&s.group_filter, "x", "dc=x")).map_err(Error::Validation)?;
        if s.group_base_dn.is_empty() && s.base_dn.is_empty() {
            return invalid("the group filter needs a base DN for groups");
        }
    }
    s.username_attribute = attribute(&s.username_attribute, "the user name attribute", true)?;
    s.display_name_attribute = attribute(&s.display_name_attribute, "the name attribute", false)?;
    s.email_attribute = attribute(&s.email_attribute, "the email attribute", false)?;
    s.group_attribute = attribute(&s.group_attribute, "the group attribute", false)?;
    s.allowed_groups = clean_list(&s.allowed_groups);
    s.admin_groups = clean_list(&s.admin_groups);
    s.library_ids.dedup();
    s.linked_accounts = 0;
    Ok(s)
}

/// Puts the user name and the DN into a filter, escaped, in one pass.
fn fill(filter: &str, username: &str, dn: &str) -> String {
    let username = names::escape_filter(username);
    filter
        .split(names::DN)
        .map(|part| part.replace(names::USERNAME, &username))
        .collect::<Vec<_>>()
        .join(&names::escape_filter(dn))
}

fn person_from(settings: &LdapSettings, entry: &Entry, typed: &str) -> Person {
    let first = |name: &str| {
        (!name.is_empty()).then(|| entry.texts(name).next()).flatten().map(str::to_owned)
    };
    let dn_subject = match names::parse_dn(&entry.dn) {
        Some(parts) => {
            let parts: Vec<String> =
                parts.iter().map(|(k, v)| format!("{k}={}", names::escape_dn(v))).collect();
            format!("dn:{}", parts.join(","))
        }
        None => format!("dn:{}", entry.dn.trim().to_lowercase()),
    };
    let id = ID_ATTRIBUTES.iter().find_map(|name| {
        let value = entry.values(name).next().filter(|v| !v.is_empty())?;
        Some(match std::str::from_utf8(value) {
            // objectGUID is sixteen bytes, which can happen to be text.
            Ok(text) if *name != "objectGUID" => format!("uuid:{}", text.trim().to_lowercase()),
            _ => format!("uuid:{}", value.iter().map(|b| format!("{b:02x}")).collect::<String>()),
        })
    });
    let groups = if settings.group_attribute.is_empty() {
        vec![]
    } else {
        entry.texts(&settings.group_attribute).take(MAX_GROUPS).map(str::to_owned).collect()
    };
    Person {
        entry: LdapEntry {
            subject: id.unwrap_or_else(|| dn_subject.clone()),
            username: first(&settings.username_attribute).unwrap_or_else(|| typed.to_owned()),
            dn: entry.dn.clone(),
        },
        dn_subject,
        display_name: first(&settings.display_name_attribute),
        email: first(&settings.email_attribute).filter(|a| a.contains('@') && a.len() <= 254),
        groups,
    }
}

/// Finds the person and, when `password` is given, checks it by signing in to the directory
/// as them. Says nothing about MBL's own accounts or groups.
async fn look_up(settings: &LdapSettings, typed: &str, password: Option<&str>) -> Checked<Person> {
    let checking = async {
        let mut connection = connect(settings).await?;
        let person = if settings.dn_template.is_empty() {
            by_search(&mut connection, settings, typed, password).await
        } else {
            by_template(&mut connection, settings, typed, password).await
        }?;
        connection.close().await;
        Ok(person)
    };
    match tokio::time::timeout(TOTAL_TIMEOUT, checking).await {
        Ok(result) => result,
        Err(_) => problem(LdapProblem::Timeout, ""),
    }
}

/// Opens the connection and signs in the service account, when there is one.
async fn connect(settings: &LdapSettings) -> Checked<Connection> {
    let address = address(settings)
        .map_err(|e| Problem { kind: LdapProblem::Connect, detail: e.to_string() })?;
    let mut connection = Connection::open(&address, &settings.ca_certificate).await?;
    if settings.dn_template.is_empty() && !settings.bind_dn.is_empty() {
        let password = settings.bind_password.as_deref().unwrap_or_default();
        connection.bind(&settings.bind_dn, password).await.map_err(|failure| match failure {
            refused @ Failure::Refused { .. } => {
                Problem { kind: LdapProblem::ServiceAccount, detail: refused.to_string() }
            }
            other => other.into(),
        })?;
    }
    Ok(connection)
}

/// Signs in as the person. Any refusal counts as a wrong password: a locked account or an
/// expired password gives other codes than 49 in some directories.
async fn check_password(connection: &mut Connection, dn: &str, password: &str) -> Checked<()> {
    connection.bind(dn, password).await.map_err(|failure| match failure {
        Failure::Refused { code: client::INVALID_CREDENTIALS, text } if text.is_empty() => {
            Problem { kind: LdapProblem::Password, detail: String::new() }
        }
        refused @ Failure::Refused { .. } => {
            Problem { kind: LdapProblem::Password, detail: refused.to_string() }
        }
        other => other.into(),
    })
}

fn wanted_attributes(settings: &LdapSettings) -> Vec<&str> {
    let mut wanted = vec![
        settings.username_attribute.as_str(),
        &settings.display_name_attribute,
        &settings.email_attribute,
        &settings.group_attribute,
    ];
    wanted.retain(|name| !name.is_empty());
    wanted.extend(ID_ATTRIBUTES);
    wanted
}

async fn by_search(
    connection: &mut Connection,
    settings: &LdapSettings,
    typed: &str,
    password: Option<&str>,
) -> Checked<Person> {
    let filter = names::filter(&fill(&settings.user_filter, typed, ""))
        .map_err(|detail| Problem { kind: LdapProblem::Search, detail })?;
    let wanted = wanted_attributes(settings);
    let found = connection
        .search(&settings.base_dn, Scope::Subtree, &filter, &wanted, 2)
        .await
        .map_err(|failure| match failure {
            Failure::Refused { code: client::NO_SUCH_OBJECT, .. } => Problem {
                kind: LdapProblem::Search,
                detail: format!("{} does not exist", settings.base_dn),
            },
            other => other.into(),
        })?;
    let entry = match found.as_slice() {
        [] => return problem(LdapProblem::UserNotFound, ""),
        [one] if !one.dn.trim().is_empty() => one,
        [_] => return problem(LdapProblem::Protocol, ""),
        _ => return problem(LdapProblem::SeveralUsers, ""),
    };
    let mut person = person_from(settings, entry, typed);
    let Some(password) = password else {
        add_groups(connection, settings, &mut person).await?;
        return Ok(person);
    };
    // The password before the groups: trouble with the groups only happens for people who
    // exist, so without the right password it would tell which names do.
    check_password(connection, &entry.dn, password).await?;
    if !settings.group_filter.is_empty() {
        // The first connection is the person's now, who may not be allowed to search.
        let mut service = connect(settings).await?;
        add_groups(&mut service, settings, &mut person).await?;
        service.close().await;
    }
    Ok(person)
}

async fn by_template(
    connection: &mut Connection,
    settings: &LdapSettings,
    typed: &str,
    password: Option<&str>,
) -> Checked<Person> {
    let dn = settings.dn_template.replace(names::USERNAME, &names::escape_dn(typed));
    let mut entry = Entry { dn: dn.clone(), ..Entry::default() };
    // Without the person's password MBL has nobody to read the entry as.
    let Some(password) = password else { return Ok(person_from(settings, &entry, typed)) };
    check_password(connection, &dn, password).await?;
    let filter = names::filter("(objectClass=*)")
        .map_err(|detail| Problem { kind: LdapProblem::Search, detail })?;
    match connection.search(&dn, Scope::Base, &filter, &wanted_attributes(settings), 1).await {
        Ok(found) => {
            if let Some(own) = found.into_iter().next().filter(|e| !e.dn.trim().is_empty()) {
                entry = own;
            }
        }
        // Some directories do not let people read their own entry; the name is enough then.
        Err(refused @ Failure::Refused { .. }) => {
            tracing::info!(target: "mbl::ldap", %dn, answer = %refused, "the person's own entry cannot be read");
        }
        Err(other) => return Err(other.into()),
    }
    let mut person = person_from(settings, &entry, typed);
    add_groups(connection, settings, &mut person).await?;
    Ok(person)
}

async fn add_groups(
    connection: &mut Connection,
    settings: &LdapSettings,
    person: &mut Person,
) -> Checked<()> {
    if settings.group_filter.is_empty() {
        return Ok(());
    }
    let filter = fill(&settings.group_filter, &person.entry.username, &person.entry.dn);
    let filter =
        names::filter(&filter).map_err(|detail| Problem { kind: LdapProblem::Search, detail })?;
    let base =
        if settings.group_base_dn.is_empty() { &settings.base_dn } else { &settings.group_base_dn };
    // "1.1" asks for no attributes: the groups' names are enough.
    let groups = connection.search(base, Scope::Subtree, &filter, &["1.1"], MAX_GROUPS).await?;
    for group in groups {
        if !person.groups.contains(&group.dn) {
            person.groups.push(group.dn);
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct LdapService {
    db: Db,
}

impl LdapService {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    async fn stored(&self) -> Result<LdapSettings> {
        let raw = SettingsRepo::new(self.db.clone()).get(SETTINGS_KEY).await?;
        Ok(raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default())
    }

    /// The settings when sign-in through the directory is on.
    pub(crate) async fn active(&self) -> Result<Option<LdapSettings>> {
        Ok(Some(self.stored().await?).filter(|s| s.enabled && !s.url.is_empty()))
    }

    pub async fn settings(&self, actor: &Actor) -> Result<LdapSettings> {
        actor.require_admin()?;
        let mut settings = self.stored().await?;
        settings.bind_password = settings.bind_password.map(|_| SECRET_SET.into());
        settings.linked_accounts = repo::count(&self.db).await?;
        Ok(settings)
    }

    pub async fn save(&self, actor: &Actor, settings: LdapSettings) -> Result<LdapSettings> {
        actor.require_admin()?;
        let settings = validated(settings, &self.stored().await?)?;
        let json =
            serde_json::to_string(&settings).map_err(|e| Error::Internal(e.to_string().into()))?;
        SettingsRepo::new(self.db.clone()).set(SETTINGS_KEY, &json).await?;
        tracing::info!(target: "mbl::ldap", by = %actor.user_id, enabled = settings.enabled, url = %settings.url, "LDAP settings saved");
        self.settings(actor).await
    }

    /// Forgets the directory and unties its accounts, which then need an MBL password.
    pub async fn remove(&self, actor: &Actor) -> Result<()> {
        actor.require_admin()?;
        SettingsRepo::new(self.db.clone()).delete(SETTINGS_KEY).await?;
        let untied = repo::clear(&self.db).await?;
        tracing::info!(target: "mbl::ldap", by = %actor.user_id, untied, "LDAP directory removed");
        Ok(())
    }

    /// Tries settings (saved or not): the connection, the service account and, when a user
    /// name is given, the whole way to an MBL account. Changes nothing.
    pub async fn test(&self, actor: &Actor, req: TestLdapRequest) -> Result<LdapTestResult> {
        actor.require_admin()?;
        let settings = validated(req.settings, &self.stored().await?)?;
        let typed = req.username.as_deref().map(str::trim).unwrap_or_default();
        let password = req.password.as_deref().filter(|p| !p.is_empty());
        let failed =
            |p: Problem, person| LdapTestResult { problem: Some(p.kind), detail: p.detail, person };
        if typed.is_empty() {
            let trying = async {
                let mut connection = connect(&settings).await?;
                if settings.dn_template.is_empty() {
                    // A name nobody has: this shows whether searching is allowed at all.
                    by_search(&mut connection, &settings, "mbl-connection-test", None).await?;
                } else {
                    // Any answer to a harmless question shows that it is an LDAP server.
                    let anything = [&[0x87, 11][..], b"objectClass"].concat();
                    match connection.search("", Scope::Base, &anything, &["1.1"], 1).await {
                        Ok(_) | Err(Failure::Refused { .. }) => {}
                        Err(other) => return Err(other.into()),
                    }
                }
                connection.close().await;
                Ok(())
            };
            let result = tokio::time::timeout(TOTAL_TIMEOUT, trying)
                .await
                .unwrap_or_else(|_| problem(LdapProblem::Timeout, ""));
            return Ok(match result {
                Err(p) if p.is_outage() => failed(p, None),
                _ => LdapTestResult { problem: None, detail: String::new(), person: None },
            });
        }
        let person = match look_up(&settings, typed, password).await {
            Ok(person) => person,
            Err(p) => return Ok(failed(p, None)),
        };
        let mut shown = LdapTestPerson {
            dn: person.entry.dn.clone(),
            username: person.entry.username.clone(),
            display_name: person.display_name.clone(),
            email: person.email.clone(),
            groups: person.groups.clone(),
            password_checked: password.is_some(),
            admin: person.in_any(&settings.admin_groups),
            account: None,
            new_account: false,
        };
        // With a DN template the entry can only be read with the person's password.
        if password.is_none() && !settings.dn_template.is_empty() {
            return Ok(LdapTestResult {
                problem: None,
                detail: String::new(),
                person: Some(shown),
            });
        }
        let found = match self.find(&settings, &person).await {
            Ok(found) => found,
            Err(p) => return Ok(failed(p, Some(shown))),
        };
        shown.account = match found {
            Found::Tied(id) | Found::ByEmail(id) => {
                UsersRepo::new(self.db.clone()).get(id).await?.map(|u| u.username)
            }
            Found::New { username } => {
                shown.new_account = true;
                Some(username)
            }
        };
        Ok(LdapTestResult { problem: None, detail: String::new(), person: Some(shown) })
    }

    /// The MBL account for a person whose password was right.
    async fn find(&self, settings: &LdapSettings, person: &Person) -> Checked<Found> {
        if !settings.allowed_groups.is_empty() && !person.in_any(&settings.allowed_groups) {
            return problem(
                LdapProblem::NotAllowed,
                if person.groups.is_empty() {
                    "the directory shows no groups for the person".into()
                } else {
                    format!("the person's groups: {}", person.groups.join("; "))
                },
            );
        }
        for subject in [&person.entry.subject, &person.dn_subject] {
            if let Some(tied) = repo::by_subject(&self.db, subject).await? {
                return Ok(Found::Tied(tied.user_id));
            }
        }
        if settings.link_by_email
            && let Some(address) = &person.email
            && let Some(user) = email::user_by_verified_email(&self.db, address).await?
            && self.may_tie(user).await?.is_ok()
            && !self.is_admin(user).await?
        {
            // Never an administrator: people can often change their own address in a
            // directory, and administrators must get in when the directory is down.
            return Ok(Found::ByEmail(user));
        }
        if !settings.auto_create {
            return problem(LdapProblem::NoAccount, "new accounts are off");
        }
        let username = username_from(&person.entry.username);
        if oidc::username_taken(&self.db, &username).await? {
            return problem(LdapProblem::NameTaken, username);
        }
        Ok(Found::New { username })
    }

    async fn is_admin(&self, user: UserId) -> Result<bool> {
        Ok(UsersRepo::new(self.db.clone()).get(user).await?.is_some_and(|u| u.is_admin))
    }

    /// Whether an account can be tied to an entry at all.
    async fn may_tie(&self, user: UserId) -> Result<std::result::Result<(), &'static str>> {
        let Some(security) = access::get_user_security_info(&self.db, user).await? else {
            return Err(Error::NotFound);
        };
        if security.is_managed {
            return Ok(Err("a managed profile has no sign-in of its own"));
        }
        if repo::for_user(&self.db, user).await?.is_some() {
            return Ok(Err("the account is already tied to a person in the directory"));
        }
        Ok(Ok(()))
    }

    /// Signs in with a name and password from the form. `typed` is the MBL name or, for an
    /// account that is not in MBL (yet), the directory's.
    pub(crate) async fn sign_in(
        &self,
        settings: &LdapSettings,
        typed: &str,
        password: &str,
    ) -> std::result::Result<User, SignInRefused> {
        match self.try_sign_in(settings, typed, password).await {
            Ok(user) => Ok(user),
            Err(p) => {
                tracing::warn!(target: "mbl::ldap", username = %typed, problem = %p.message(), "no sign-in through the directory");
                Err(match p.kind {
                    LdapProblem::NotAllowed => SignInRefused::NotAllowed,
                    LdapProblem::NoAccount | LdapProblem::NameTaken => SignInRefused::NoAccount,
                    _ if p.is_outage() => SignInRefused::Unavailable,
                    _ => SignInRefused::Credentials,
                })
            }
        }
    }

    async fn try_sign_in(
        &self,
        settings: &LdapSettings,
        typed: &str,
        password: &str,
    ) -> Checked<User> {
        let typed = match repo::for_account(&self.db, typed).await? {
            Some(tied) => tied.entry.username,
            None => typed.to_owned(),
        };
        // Before anything is sent: a server may accept an empty password without checking.
        if typed.is_empty() || typed.len() > 256 || password.is_empty() {
            return problem(LdapProblem::Password, "empty name or password");
        }
        let person = look_up(settings, &typed, Some(password)).await?;
        let users = UsersRepo::new(self.db.clone());
        let now = now_ms();
        let user = match self.find(settings, &person).await? {
            Found::Tied(user) => user,
            Found::ByEmail(user) => {
                repo::link(&self.db, user, &person.entry, now).await?;
                tracing::info!(target: "mbl::ldap", user_id = %user, "account tied to the directory by confirmed email");
                user
            }
            Found::New { username } => match self.create(settings, &person, &username).await {
                // Two first sign-ins at once: the other one made the account.
                Err(Error::Conflict(m)) => {
                    match repo::by_subject(&self.db, &person.entry.subject).await? {
                        Some(tied) => tied.user_id,
                        None => return problem(LdapProblem::NameTaken, m),
                    }
                }
                made => made?,
            },
        };
        repo::signed_in(&self.db, user, &person.entry, now).await?;
        if !settings.admin_groups.is_empty() {
            let want = person.in_any(&settings.admin_groups);
            match follow_admin_groups(&users, user, want).await? {
                AdminChange::None => {}
                AdminChange::Changed => {
                    tracing::info!(target: "mbl::ldap", user_id = %user, admin = want, "administrator role set from directory groups");
                }
                AdminChange::LastAdminKept => {
                    tracing::warn!(target: "mbl::ldap", user_id = %user, "not in an admin group, but the last administrator stays one");
                }
            }
        }
        match users.get(user).await? {
            Some(user) => Ok(user),
            None => problem(LdapProblem::NoAccount, "the account was deleted meanwhile"),
        }
    }

    async fn create(
        &self,
        settings: &LdapSettings,
        person: &Person,
        username: &str,
    ) -> Result<UserId> {
        let display: String = person
            .display_name
            .as_deref()
            .unwrap_or(username)
            .chars()
            .filter(|c| !c.is_control())
            .take(100)
            .collect();
        // Nobody knows this password, so the account is closed when the directory is removed.
        let password = mbl_auth::new_token()?.value;
        let hash = crate::blocking(move || mbl_auth::hash_password(&password)).await?;
        let is_admin = person.in_any(&settings.admin_groups);
        let new_user =
            NewUser { username, display_name: display.trim(), password_hash: &hash, is_admin };
        let user = repo::create_account(
            &self.db,
            &new_user,
            &settings.library_ids,
            &person.entry,
            now_ms(),
        )
        .await?;
        if let Some(address) = person.email.as_deref() {
            // Not confirmed: directories often let people write their own address. A taken
            // address is skipped, and the account works without it.
            if let Err(e) = email::set(&self.db, user, Some(address), false).await {
                tracing::info!(target: "mbl::ldap", user_id = %user, error = %e, "email from the directory not stored");
            }
        }
        tracing::info!(target: "mbl::ldap", user_id = %user, username = %username, admin = is_admin, "account made at first sign-in through the directory");
        Ok(user)
    }

    /// Where an accepted password came from, so a remembered one (Subsonic) stops counting
    /// when the settings change.
    pub(crate) fn fingerprint(settings: &LdapSettings) -> String {
        let json = serde_json::to_vec(settings).unwrap_or_default();
        let hash: String = Sha256::digest(json).iter().map(|b| format!("{b:02x}")).collect();
        format!("ldap:{hash}")
    }

    /// The person an account is tied to, while the directory is on.
    pub(crate) async fn tied(&self, user: UserId) -> Result<Option<(LdapSettings, LdapIdentity)>> {
        let Some(settings) = self.active().await? else { return Ok(None) };
        Ok(repo::for_user(&self.db, user).await?.map(|identity| (settings, identity)))
    }

    /// Whether this is the signed-in person's own password, asked again before something
    /// important: in the directory for a tied account, else MBL's.
    pub(crate) async fn own_password_ok(&self, user: UserId, password: &str) -> Result<bool> {
        if let Some((settings, identity)) = self.tied(user).await? {
            if password.is_empty() {
                return Ok(false);
            }
            return match look_up(&settings, &identity.entry.username, Some(password)).await {
                Ok(person) => Ok(person.is(&identity.entry)),
                Err(p) if p.is_outage() => {
                    tracing::warn!(target: "mbl::ldap", user_id = %user, problem = %p.message(), "a password could not be checked");
                    Err(Error::Unavailable(
                        "The directory (LDAP) that keeps your password does not answer".into(),
                    ))
                }
                Err(_) => Ok(false),
            };
        }
        let users = UsersRepo::new(self.db.clone());
        let me = users.get(user).await?.ok_or(Error::Unauthorized)?;
        let Some((_, hash)) = users.get_credentials(&me.username).await? else {
            return Ok(false);
        };
        let password = password.to_owned();
        crate::blocking(move || Ok(mbl_auth::verify_password(&password, &hash))).await
    }

    /// Refuses to set an MBL password that would never be asked for.
    pub(crate) async fn check_password_is_here(&self, user: UserId) -> Result<()> {
        if self.tied(user).await?.is_some() {
            return invalid(
                "This account signs in through the directory (LDAP). Change the password there.",
            );
        }
        Ok(())
    }

    /// The accounts tied to the directory.
    pub async fn accounts(&self, actor: &Actor) -> Result<Vec<LdapAccount>> {
        actor.require_admin()?;
        Ok(repo::list(&self.db)
            .await?
            .into_iter()
            .map(|i| LdapAccount {
                user_id: i.user_id,
                username: i.account,
                directory_name: i.entry.username,
                dn: i.entry.dn,
                last_login_at: i.last_login_at,
            })
            .collect())
    }

    /// Ties an existing MBL account to a person in the directory, whose password it then
    /// uses. The account keeps its history, lists and permissions.
    pub async fn link(
        &self,
        actor: &Actor,
        user: UserId,
        directory_name: &str,
    ) -> Result<Vec<LdapAccount>> {
        actor.require_admin()?;
        let settings = self.stored().await?;
        if settings.url.is_empty() {
            return invalid("Set up the directory first");
        }
        let name = directory_name.trim();
        if name.is_empty() || name.len() > 256 {
            return invalid("Enter the person's user name in the directory");
        }
        self.may_tie(user).await?.map_err(|text| Error::Validation(text.into()))?;
        if self.is_admin(user).await? && !repo::other_local_admin(&self.db, user).await? {
            return invalid(
                "The last administrator with an MBL password must keep it, to get in when the \
                 directory is down",
            );
        }
        let person =
            look_up(&settings, name, None).await.map_err(|p| Error::Validation(p.message()))?;
        if repo::by_subject(&self.db, &person.dn_subject).await?.is_some() {
            return Err(Error::Conflict("this person is already tied to another account".into()));
        }
        repo::link(&self.db, user, &person.entry, now_ms()).await?;
        tracing::info!(target: "mbl::ldap", by = %actor.user_id, user_id = %user, dn = %person.entry.dn, "account tied to the directory");
        self.accounts(actor).await
    }

    /// Unties an account; it then signs in with an MBL password (its old one, or one an
    /// administrator sets).
    pub async fn unlink(&self, actor: &Actor, user: UserId) -> Result<()> {
        actor.require_admin()?;
        if !repo::unlink(&self.db, user).await? {
            return Err(Error::NotFound);
        }
        tracing::info!(target: "mbl::ldap", by = %actor.user_id, user_id = %user, "account untied from the directory");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn settings() -> LdapSettings {
        LdapSettings {
            enabled: true,
            url: "ldaps://ldap.example.com".into(),
            bind_dn: "cn=mbl,dc=example,dc=com".into(),
            bind_password: Some("typed".into()),
            base_dn: "dc=example,dc=com".into(),
            ..LdapSettings::default()
        }
    }

    fn check(change: impl FnOnce(&mut LdapSettings)) -> Result<LdapSettings> {
        let mut s = settings();
        change(&mut s);
        validated(s, &settings())
    }

    #[test]
    fn unencrypted_addresses_only_at_home() {
        let to = |url: &str, start_tls: bool| {
            address(&LdapSettings { url: url.into(), start_tls, ..settings() })
                .map(|a| (a.host, a.port, a.security))
        };
        assert_eq!(to("ldaps://LDAP.example.com", false).unwrap(), {
            ("ldap.example.com".into(), 636, Security::Tls)
        });
        assert_eq!(to("ldap://ldap.example.com:1389/", true).unwrap(), {
            ("ldap.example.com".into(), 1389, Security::StartTls)
        });
        for home in ["192.168.1.10", "10.0.0.2", "127.0.0.1", "[::1]", "localhost", "openldap"] {
            assert_eq!(to(&format!("ldap://{home}"), false).unwrap().2, Security::None, "{home}");
        }
        for refused in [
            "ldap://ldap.example.com",
            "ldap://8.8.8.8",
            "http://192.168.1.10",
            "ldaps://",
            "ldaps://a:b@192.168.1.10",
            "ldaps://192.168.1.10/dc=x",
            "192.168.1.10",
        ] {
            assert!(to(refused, false).is_err(), "{refused}");
        }
    }

    #[test]
    fn the_stored_password_stays_with_its_server() {
        let kept = check(|s| s.bind_password = Some(SECRET_SET.into())).unwrap();
        assert_eq!(kept.bind_password.as_deref(), Some("typed"));
        for change in [
            (|s: &mut LdapSettings| s.url = "ldaps://other.example.com".into()) as fn(&mut _),
            |s| s.url = "ldaps://ldap.example.com:1636".into(),
            |s| {
                s.url = "ldap://ldap.example.com:636".into();
                s.start_tls = true;
            },
        ] {
            let moved = check(|s| {
                change(s);
                s.bind_password = Some(SECRET_SET.into());
            });
            assert!(moved.is_err());
        }
        assert!(check(|s| s.bind_password = None).is_err());
        // A template needs no service account, and searching without one is allowed.
        let template = check(|s| s.dn_template = "uid={username},dc=example".into()).unwrap();
        assert_eq!((template.bind_dn.as_str(), template.bind_password), ("", None));
        assert_eq!(check(|s| s.bind_dn = " ".into()).unwrap().bind_password, None);
        assert!(!format!("{:?}", settings()).contains("typed"));
    }

    #[test]
    fn names_are_escaped_where_they_are_put_in() {
        assert_eq!(fill("(uid={username})", "a*)(b", ""), "(uid=a\\2a\\29\\28b)");
        // A name that looks like a placeholder is not filled in once more.
        let both = fill("(|(member={dn})(uid={username}))", "{dn}", "cn={username}");
        assert!(!both.contains("cn={dn}"), "{both}");
        assert!(check(|s| s.user_filter = "(uid=anna)".into()).is_err());
        assert!(check(|s| s.user_filter = "(uid={username}".into()).is_err());
        assert!(check(|s| s.dn_template = "{username}@example.com".into()).is_err());
        assert!(check(|s| s.group_filter = "(cn=films)".into()).is_err());
        assert!(check(|s| s.username_attribute = "uid)(x".into()).is_err());
    }

    fn entry(id: Option<(&str, &[u8])>) -> Entry {
        let mut attributes = vec![
            ("uid".to_owned(), vec![b"Anna".to_vec()]),
            ("memberof".to_owned(), vec![b"CN=Films, OU=Groups, DC=example".to_vec()]),
        ];
        attributes.extend(id.map(|(name, value)| (name.to_owned(), vec![value.to_vec()])));
        Entry { dn: "UID=anna, DC=Example".into(), attributes }
    }

    #[test]
    fn a_person_is_known_by_a_lasting_id_and_by_groups() {
        let person = person_from(&settings(), &entry(None), "anna");
        assert_eq!(person.entry.subject, "dn:uid=anna,dc=example");
        assert_eq!(person.entry.username, "Anna");
        let with_id = person_from(&settings(), &entry(Some(("entryUUID", b"AB-12"))), "anna");
        assert_eq!(with_id.entry.subject, "uuid:ab-12");
        assert!(with_id.is(&person.entry), "tied before the id could be read");
        assert!(!person.is(&with_id.entry));
        // Active Directory's id is sixteen bytes, also when they happen to be text.
        let guid = person_from(&settings(), &entry(Some(("objectGUID", b"0123456789abcdef"))), "a");
        assert_eq!(guid.entry.subject, "uuid:30313233343536373839616263646566");

        for (wanted, member) in [
            ("films", true),
            ("cn=films,ou=groups,dc=example", true),
            ("groups", false),
            ("cn=films,ou=other,dc=example", false),
            ("film", false),
        ] {
            assert_eq!(person.in_any(&[wanted.into()]), member, "{wanted}");
        }
        assert!(!person.in_any(&[]));
    }
}
