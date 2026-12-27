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
/// Marks an encrypted value. Base32 secrets never contain a dot.
const PREFIX: &str = "v1.";
const KEY_LEN: usize = 32;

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
        let Some(hex) = stored.strip_prefix(PREFIX) else {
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
}

fn unavailable() -> Error {
    Error::Unavailable(format!(
        "two-factor secrets cannot be read: {KEY_FILE} is missing or belongs to another database"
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
    format!("users.totp_secret:{user_id}")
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
    let depends = rows.iter().any(|(_, s, enabled)| s.starts_with(PREFIX) && *enabled != 0);

    let secrets = match load_or_create(&file, db_path, !depends) {
        Ok(secrets) => secrets,
        Err(error) => {
            tracing::error!(%error, file = %file.display(),
                "the key for two-factor secrets cannot be used; accounts with an authenticator \
                 app cannot sign in with a password until the file is put back, or two-factor is \
                 turned off with `mbl-server disable-2fa <username>`");
            return Ok(SecretBox { key: None });
        }
    };

    let mut wrong = 0;
    let mut plain = Vec::new();
    for (id, stored, enabled) in &rows {
        if !stored.starts_with(PREFIX) {
            plain.push((*id, stored));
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
    if !plain.is_empty() {
        encrypt_old(pool, &secrets, &plain).await?;
        tracing::info!(accounts = plain.len(), "encrypted two-factor secrets in the database");
    }
    Ok(secrets)
}

async fn encrypt_old(
    pool: &SqlitePool,
    secrets: &SecretBox,
    plain: &[(i64, &String)],
) -> Result<()> {
    // Overwrite the old text in the file instead of leaving it in unused space.
    sqlx::query("PRAGMA secure_delete = ON").execute(pool).await?;
    let mut tx = pool.begin().await?;
    for (id, secret) in plain {
        sqlx::query("UPDATE users SET totp_secret = ? WHERE id = ? AND totp_secret = ?")
            .bind(secrets.seal(&totp_context(*id), secret)?)
            .bind(id)
            .bind(secret)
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
