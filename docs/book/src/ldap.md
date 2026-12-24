# Sign-in through LDAP

If the people in your home or club already have accounts in an **LDAP directory** (OpenLDAP,
lldap, FreeIPA, Authentik's LDAP outpost, Active Directory), they can use the same name and
password in MBL.

Nobody has to do anything new: they type their directory name and password in MBL's ordinary
sign-in form, on the web, in the Android, TV, Quest and Windows apps, and in Jellyfin and
Subsonic apps.

If your directory comes with a sign-in page (Authentik, Authelia, Keycloak …), look at
[single sign-on](sso.md) too: there MBL never sees the password. LDAP is the choice when every
app should take the same password. Both can be on at once.

## How it works

1. MBL first checks the password against MBL's own account with that name, if there is one.
2. If that does not fit, MBL looks the person up in the directory and signs in *to the
   directory* as them, with the password they typed. The directory decides whether it is right.
3. MBL reads the person's groups and checks the allowed groups, if you listed any.
4. MBL finds the account to sign in to: the one tied to the person, else the one with the same
   confirmed email (if you allow that), else a new one (if you allow that).

A **tied** account is checked against the directory only. MBL's own accounts keep their MBL
password and work when the directory is down. Keep at least one administrator of MBL's own;
MBL refuses to tie the last one.

The directory should answer within 5 seconds. MBL gives it no longer than that for a whole
sign-in, since the apps do not wait much longer, and then says that the directory does not answer.

Step 2 also happens when someone mistypes the password of an MBL account of their own, an
administrator's too: the mistyped password is then sent to the directory. MBL must not show
which names it knows, so it asks the directory about every one. If the
directory locks accounts after a number of wrong passwords, those attempts count there. MBL
allows five attempts a minute per name and per address.

## Setting it up

Open **Administration → Server settings → Users & sign-in → User directory (LDAP)**.

| Setting | Meaning |
|---|---|
| Address | `ldaps://ldap.example.com` (port 636), or `ldap://ldap.example.com` (port 389) with **StartTLS**. Another port goes at the end, like `:3890`. |
| CA certificate (PEM) | Only when the directory's certificate is signed by a CA of your own. MBL then trusts that CA and nothing else. The name in the address must be one the certificate is made out to. |
| How MBL finds people | **Search with a service account** suits most directories. **Build the DN from the user name** needs no service account, but everyone must be in the same place. |
| Service account | The DN and password of an account that may read people and their groups, and nothing more. Leave the DN empty if the directory lets anyone search. |
| Base DN, user filter | Where and how a person is found. `{username}` is what the person typed; the filter must find exactly one entry. |
| Attributes | Which attributes hold the user name, the display name, the email address and the groups. |
| Group filter | For directories that do not list the groups on the person. `{dn}` is the person's DN. |
| Allowed groups | One per line, by name (`mbl-users`) or full DN. Empty: everyone MBL finds. |
| Administrator groups | One per line. When filled in, membership decides at every sign-in who is an administrator among the directory's people. The last administrator is never demoted. |

Press **Test** before you turn it on. Without a name it tries the connection, the service
account and a search. With a name and password it goes the whole way and shows the groups MBL
sees and which account the person would get. It changes nothing.

Plain `ldap://` without StartTLS sends every password readable over the network. MBL allows it
only for a server on the home network or in the same Docker network (a private address or a name
without dots), and warns about it.

### OpenLDAP

| | |
|---|---|
| Service account | `cn=mbl,ou=services,dc=example,dc=com` |
| Base DN | `ou=people,dc=example,dc=com` |
| User filter | `(&(objectClass=inetOrgPerson)(uid={username}))` |

People only have `memberOf` when the *memberof* overlay is on. Without it, use the group filter
`(member={dn})`, or `(memberUid={username})` for `posixGroup`, and set **Base DN for groups** to
`ou=groups,dc=example,dc=com`.

### lldap

| | |
|---|---|
| Address | `ldap://lldap:3890` in the same Docker network, or `ldaps://…:6360` when you gave it a certificate |
| Service account | `uid=mbl,ou=people,dc=example,dc=com`, a member of `lldap_strict_readonly` |
| Base DN | `ou=people,dc=example,dc=com` |
| User filter | `(uid={username})` |

### FreeIPA

| | |
|---|---|
| Service account | `uid=mbl,cn=sysaccounts,cn=etc,dc=example,dc=com` |
| Base DN | `cn=users,cn=accounts,dc=example,dc=com` |
| User filter | `(uid={username})` |

FreeIPA has a CA of its own: paste `/etc/ipa/ca.crt`.

### Authentik

Make an *LDAP provider* with an outpost.

| | |
|---|---|
| Service account | `cn=mbl,ou=users,dc=ldap,dc=goauthentik,dc=io` |
| Base DN | `dc=ldap,dc=goauthentik,dc=io` |
| User filter | `(&(objectClass=user)(cn={username}))` |
| User name attribute | `cn` |
| Display name attribute | `name` |

### Active Directory

| | |
|---|---|
| Address | `ldaps://dc1.example.com` |
| Service account | its DN, such as `CN=MBL,OU=Services,DC=example,DC=com` |
| Base DN | `DC=example,DC=com` |
| User filter | `(&(objectClass=user)(sAMAccountName={username}))` |
| User name attribute | `sAMAccountName` |
| Display name attribute | `displayName` |

- `memberOf` lists only the groups a person is in directly, and never the primary group
  (*Domain Users*). For groups inside groups, use the group filter
  `(member:1.2.840.113556.1.4.1941:={dn})`.
- The DN template cannot be `{username}@example.com`; use a service account.
- MBL does not follow referrals to other domains. For several domains, use the global catalog:
  `ldaps://dc1.example.com:3269`.

These tables follow each product's usual layout. MBL's own tests run against a small directory
made for the tests, not against these products, so let **Test** have the last word.

## Accounts

**New accounts.** With **Make an MBL account the first time someone signs in**, a person gets an
MBL account with their directory name and the libraries you ticked. If an MBL account that is not
tied has the name, MBL refuses instead: it could be someone else.

**Accounts that exist already.** Under **Accounts tied to the directory**, choose the MBL account
and type the person's name in the directory. They keep their history, lists and rights. Or turn on
**Use the MBL account with the same confirmed email**; do so only if people cannot change
their own email address in the directory. It never applies to administrators.

**Passwords** of tied accounts are changed in the directory. MBL refuses to change them, and
**Forgot password** sends nothing for them.

**Two-step sign-in** in MBL still applies, and administrators away from home need it as before.

**When someone leaves.** A person removed from the directory, or from the allowed groups, cannot
sign in again. Devices that are already signed in stay so, though, and each use keeps the sign-in
going for another 30 days. To end it, delete the account under **Users**; or, to keep the account,
**Untie** it and give it a temporary password there, which signs it out everywhere (so does the
MCP tool `revoke_sessions`). Subsonic apps send the password every time; there MBL remembers a
right one for up to ten minutes.

**Turning it off.** With the switch off, or after **Remove**, tied accounts need an MBL password:
the one they had before, or one an administrator sets. Accounts made at a first sign-in have none
anybody knows. **Remove** also unties all accounts.

## When it does not work

The sign-in page says no more than that the sign-in failed, unless the password was right
(*not in a group …*, *no account …*) or the directory does not answer. **Test** says the rest:

| Test says | Look at |
|---|---|
| Cannot connect; did not answer in time | Address, port, firewall. In Docker, `localhost` is MBL's own container. |
| Certificate not accepted | The name in the address must be in the certificate, and the CA certificate must be the one that signed it. |
| Could not be encrypted | The server may not offer StartTLS; try `ldaps://`. |
| Refused the service account | The full DN, not just the name, and the password. |
| Refused the search | Base DN, filter, and what the service account may read. |
| Nobody matches; more than one matches | The user filter and the base DN. |
| Not in any of the allowed groups | The groups MBL saw are listed below the answer. None at all: set a group filter, or let the service account read `memberOf`. |

The server log has the same reasons under `mbl::ldap`, never with passwords.
