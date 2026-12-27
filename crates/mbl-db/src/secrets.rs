//! Secrets MBL has to read back (unlike passwords, which are hashed) are encrypted in the
//! database with a key kept in a file beside it, so a copy of the database alone, such as a
//! backup, does not give them away. It does not protect against someone who can read the whole
//! data folder.

use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::rand;
use mbl_core::{Error, Result};
use sqlx::sqlite::SqlitePool;

/// The key's file name, in the folder of the database.
pub const KEY_FILE: &str = "secret.key";
/// Marks an encrypted value; see [`sealed`].
const PREFIX: &str = "v1.";
const KEY_LEN: usize = 32;
const TAG_LEN: usize = 16;

/// The columns with secrets: table, column, and the column that names the row, if the value is
/// bound to it. Server settings are listed by [`is_secret_setting`] instead.
const COLUMNS: &[(&str, &str, Option<&str>)] = &[
    ("trakt_accounts", "access_token", Some("user_id")),
    ("trakt_accounts", "refresh_token", Some("user_id")),
    ("spotify_accounts", "access_token", Some("user_id")),
    ("spotify_accounts", "refresh_token", Some("user_id")),
    ("tmdb_accounts", "session_id", Some("user_id")),
    ("tmdb_accounts", "request_token", Some("user_id")),
    ("mdblist_accounts", "api_key", Some("user_id")),
    ("friend_servers", "token", Some("user_id")),
    ("webhooks", "secret", None),
    ("remote_nodes", "stream_secret", None),
    ("plugin_configs", "settings", Some("plugin_id")),
];

/// Whether a server setting is encrypted: passwords, keys and tokens by the end of their name,
/// so that a new one is covered from the start, and the settings that hold such a value inside.
pub(crate) fn is_secret_setting(key: &str) -> bool {
    const ENDINGS: [&str; 6] =
        ["_password", "_api_key", "_token", "_secret", "_key_pem", "_vapid_key"];
    const WHOLE: [&str; 5] = [
        "ldap",
        "oidc_providers",
        "linked_servers",
        "linked_server_user_tokens",
        "tls_acme_account",
    ];
    ENDINGS.iter().any(|end| key.ends_with(end)) || WHOLE.contains(&key)
}

/// What a value is bound to, so that it cannot be moved to another row or column.
pub(crate) fn place(column: &str, row: impl std::fmt::Display) -> String {
    format!("{column}:{row}")
}

/// Whether a stored value is encrypted. A key someone was given may begin with `v1.` too, so
/// the rest has to look right.
fn sealed(stored: &str) -> bool {
    stored.strip_prefix(PREFIX).is_some_and(|hex| {
        hex.len() >= 2 * (NONCE_LEN + TAG_LEN)
            && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Encrypts and decrypts with the server's key, or refuses when there is none it can use.
pub(crate) struct SecretBox {
    key: Option<LessSafeKey>,
}

impl std::fmt::Debug for SecretBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretBox").field("has_key", &self.key.is_some()).finish()
    }
}

impl SecretBox {
    fn new(bytes: &[u8]) -> Result<Self> {
        let key = UnboundKey::new(&AES_256_GCM, bytes).map_err(|_| unavailable())?;
        Ok(Self { key: Some(LessSafeKey::new(key)) })
    }

    /// `context` binds the value to its place, so that it cannot be moved to another account.
    pub(crate) fn seal(&self, context: &str, plain: &str) -> Result<String> {
        let key = self.key.as_ref().ok_or_else(unavailable)?;
        let mut nonce = [0u8; NONCE_LEN];
        rand::fill(&mut nonce).map_err(Error::internal)?;
        let mut data = plain.as_bytes().to_vec();
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(context.as_bytes()),
            &mut data,
        )
        .map_err(Error::internal)?;
        let hex: String = nonce.iter().chain(&data).map(|b| format!("{b:02x}")).collect();
        Ok(format!("{PREFIX}{hex}"))
    }

    /// The text of a stored value; one from before encryption is returned as it is.
    pub(crate) fn open(&self, context: &str, stored: &str) -> Result<String> {
        let Some(hex) = stored.strip_prefix(PREFIX).filter(|_| sealed(stored)) else {
            return Ok(stored.to_owned());
        };
        let key = self.key.as_ref().ok_or_else(unavailable)?;
        let mut data = from_hex(hex).filter(|d| d.len() > NONCE_LEN).ok_or_else(unavailable)?;
        let mut sealed = data.split_off(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(&data).map_err(|_| unavailable())?;
        let plain = key
            .open_in_place(nonce, Aad::from(context.as_bytes()), &mut sealed)
            .map_err(|_| unavailable())?;
        String::from_utf8(plain.to_vec()).map_err(|_| unavailable())
    }

    /// Like [`Self::open`], but a value the key does not fit counts as not there: the service it
    /// belongs to then has to be set up again, and the rest of the server goes on.
    pub(crate) fn open_or_missing(&self, context: &str, stored: &str) -> Option<String> {
        self.open(context, stored)
            .inspect_err(|error| tracing::debug!(%error, context, "a stored secret was left out"))
            .ok()
    }
}

fn unavailable() -> Error {
    Error::Unavailable(format!(
        "stored passwords and keys cannot be read: {KEY_FILE} is missing or belongs to another \
         database"
    ))
}

fn from_hex(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) || !hex.is_ascii() {
        return None;
    }
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()).collect()
}

/// What the secret of a user's authenticator is bound to.
pub(crate) fn totp_context(user_id: i64) -> String {
    place("users.totp_secret", user_id)
}

/// Load the key, make one the first time, and encrypt secrets that are still plain text.
///
/// Never stops the server: without a usable key everything else works, and the log says what to
/// do. A missing key is not replaced while an account depends on it, since the right file may
/// still be put back. Runs before migrations, so that the backup made then holds no plain text.
pub(crate) async fn prepare(pool: &SqlitePool, db_path: &Path) -> Result<SecretBox> {
    let file = db_path.with_file_name(KEY_FILE);
    let has_column: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('users') WHERE name = 'totp_secret')",
    )
    .fetch_one(pool)
    .await?;
    let rows: Vec<(i64, String, i64)> = if has_column {
        sqlx::query_as(
            "SELECT id, totp_secret, totp_enabled FROM users WHERE totp_secret IS NOT NULL",
        )
        .fetch_all(pool)
        .await?
    } else {
        Vec::new()
    };
    let depends = rows.iter().any(|(_, s, enabled)| sealed(s) && *enabled != 0);

    let secrets = match load_or_create(&file, db_path, !depends) {
        Ok(secrets) => secrets,
        Err(error) => {
            tracing::error!(%error, file = %file.display(),
                "the key for stored passwords and keys cannot be used; the services they belong to \
                 are off, and accounts with an authenticator app cannot sign in with a password, \
                 until the file is put back, or two-factor is turned off with \
                 `mbl-server disable-2fa <username>`");
            return Ok(SecretBox { key: None });
        }
    };

    let mut wrong = 0;
    let mut plain = Vec::new();
    for (id, stored, enabled) in &rows {
        if !sealed(stored) {
            plain.push(Plain {
                table: "users",
                column: "totp_secret",
                rowid: *id,
                context: totp_context(*id),
                value: stored.clone(),
            });
        } else if *enabled != 0 && secrets.open(&totp_context(*id), stored).is_err() {
            wrong += 1;
        }
    }
    if wrong > 0 {
        tracing::error!(accounts = wrong, file = %file.display(),
            "the key belongs to another database; these accounts cannot use their authenticator \
             app until the right file is put back, or two-factor is turned off with \
             `mbl-server disable-2fa <username>`");
    }
    let (others, lost) = other_secrets(pool, &secrets).await?;
    if lost > 0 {
        tracing::error!(values = lost, file = %file.display(),
            "the key does not fit these stored passwords and keys; the services they belong to \
             are off until the right file is put back, or they are set up again");
    }
    plain.extend(others);
    if !plain.is_empty() {
        encrypt_old(pool, &secrets, &plain).await?;
        tracing::info!(values = plain.len(), "encrypted stored passwords and keys");
    }
    Ok(secrets)
}

/// A secret that is still plain text. The names come from this file, never from outside.
struct Plain {
    table: &'static str,
    column: &'static str,
    rowid: i64,
    context: String,
    value: String,
}

/// Every stored secret besides the authenticators': the plain ones, and how many the key does
/// not fit.
async fn other_secrets(pool: &SqlitePool, secrets: &SecretBox) -> Result<(Vec<Plain>, usize)> {
    let mut found = Vec::new();
    for &(table, column, row) in COLUMNS {
        // An older database may not have the table yet.
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pragma_table_info(?) WHERE name = ?)")
                .bind(table)
                .bind(column)
                .fetch_one(pool)
                .await?;
        if !exists {
            continue;
        }
        let row = row.unwrap_or("''");
        let values: Vec<(i64, String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT rowid, CAST({row} AS TEXT), {column} FROM {table}
             WHERE {column} IS NOT NULL AND {column} <> ''"
        )))
        .fetch_all(pool)
        .await?;
        let name = format!("{table}.{column}");
        found.extend(values.into_iter().map(|(rowid, row, value)| Plain {
            table,
            column,
            rowid,
            context: place(&name, row),
            value,
        }));
    }
    let has_settings: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pragma_table_info('settings'))")
            .fetch_one(pool)
            .await?;
    if has_settings {
        let values: Vec<(i64, String, String)> =
            sqlx::query_as("SELECT rowid, key, value FROM settings WHERE value <> ''")
                .fetch_all(pool)
                .await?;
        found.extend(values.into_iter().filter(|(_, key, _)| is_secret_setting(key)).map(
            |(rowid, key, value)| Plain {
                table: "settings",
                column: "value",
                rowid,
                context: place("settings", key),
                value,
            },
        ));
    }
    let (closed, plain): (Vec<_>, Vec<_>) = found.into_iter().partition(|s| sealed(&s.value));
    let wrong = closed.iter().filter(|s| secrets.open(&s.context, &s.value).is_err()).count();
    Ok((plain, wrong))
}

async fn encrypt_old(pool: &SqlitePool, secrets: &SecretBox, plain: &[Plain]) -> Result<()> {
    // Overwrite the old text in the file instead of leaving it in unused space.
    sqlx::query("PRAGMA secure_delete = ON").execute(pool).await?;
    let mut tx = pool.begin().await?;
    for Plain { table, column, rowid, context, value } in plain {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET {column} = ? WHERE rowid = ? AND {column} = ?"
        )))
        .bind(secrets.seal(context, value)?)
        .bind(rowid)
        .bind(value)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(pool).await?;
    sqlx::query("PRAGMA secure_delete = OFF").execute(pool).await?;
    Ok(())
}

fn load_or_create(file: &Path, db_path: &Path, may_create: bool) -> std::io::Result<SecretBox> {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound && may_create => create(file, db_path)?,
        Err(error) => return Err(error),
    };
    if bytes.len() != KEY_LEN {
        return Err(std::io::Error::new(ErrorKind::InvalidData, "the file is not a key"));
    }
    SecretBox::new(&bytes).map_err(std::io::Error::other)
}

/// Written under another name first: a key cut short by a power failure would lock people out.
fn create(file: &Path, db_path: &Path) -> std::io::Result<Vec<u8>> {
    let mut key = vec![0u8; KEY_LEN];
    rand::fill(&mut key).map_err(std::io::Error::other)?;
    let mut temp: PathBuf = file.to_owned();
    temp.set_extension(format!("{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let written = (|| {
        let mut out = options.open(&temp)?;
        out.write_all(&key)?;
        out.sync_all()?;
        same_owner(db_path, &temp)?;
        std::fs::rename(&temp, file)
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    // Two processes may start at once: the file that is there now is the key.
    std::fs::read(file)
}

/// A command run as root must leave a key the server's own account can read.
fn same_owner(db_path: &Path, file: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, chown};
        let owner = std::fs::metadata(db_path)?;
        let own = std::fs::metadata(file)?;
        if (owner.uid(), owner.gid()) != (own.uid(), own.gid()) {
            chown(file, Some(owner.uid()), Some(owner.gid()))?;
        }
    }
    #[cfg(not(unix))]
    let _ = (db_path, file);
    Ok(())
}
