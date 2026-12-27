use std::time::Duration;

use camino::{Utf8Path, Utf8PathBuf};
use mbl_core::{Error, Result};
use sha2::{Digest, Sha384};
use sqlx::migrate::Migrator;
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous,
};

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

#[derive(Debug, Clone)]
pub struct DbOptions {
    /// SQLite page cache per connection, in KiB.
    pub cache_kib: u32,
    pub read_connections: u32,
}

impl Default for DbOptions {
    fn default() -> Self {
        Self { cache_kib: 16 * 1024, read_connections: 4 }
    }
}

impl DbOptions {
    /// Scale the page cache with system RAM: RAM/256, clamped to 8–64 MiB.
    pub fn for_memory(total_bytes: Option<u64>, cpus: usize) -> Self {
        let cache_kib = total_bytes
            .map(|b| (b / 256 / 1024).clamp(8 * 1024, 64 * 1024) as u32)
            .unwrap_or(16 * 1024);
        let read_connections = cpus.clamp(2, 8) as u32;
        Self { cache_kib, read_connections }
    }
}

/// Database handle with separate read and write pools (single-writer pattern).
#[derive(Debug, Clone)]
pub struct Db {
    pub read: SqlitePool,
    pub write: SqlitePool,
    /// One pointer for everything else: nearly every service holds a copy of this handle, so a
    /// field here makes them all bigger, and debug builds run out of stack.
    pub(crate) shared: std::sync::Arc<Shared>,
}

#[derive(Debug)]
pub(crate) struct Shared {
    /// Server settings, kept in memory by [`crate::repo::settings::SettingsRepo`].
    pub(crate) settings: std::sync::Mutex<crate::repo::settings::SettingsCache>,
    /// Encrypts what must be readable again, such as two-factor secrets.
    pub(crate) secrets: crate::secrets::SecretBox,
}

impl Db {
    /// Open (or create) the database, back it up if migrations are pending, and migrate.
    pub async fn connect(path: &Utf8Path, opts: &DbOptions) -> Result<Self> {
        let existed = std::fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false);

        // Connections stay open for the life of the server: sqlx closes idle ones after 10
        // minutes and every one after 30 by default, which throws away each connection's page
        // cache, and reopening reads the files again. On an SD card that Frigate also records
        // to, that alone took seconds.
        let write = SqlitePoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(
                base_options(path, opts)
                    .create_if_missing(true)
                    .journal_mode(SqliteJournalMode::Wal),
            )
            .await?;

        if existed {
            adopt_line_ending_checksums(&write).await?;
        }
        let secrets = crate::secrets::prepare(&write, path.as_std_path()).await?;
        if existed && has_pending_migrations(&write).await? {
            backup_before_migrate(&write, path).await?;
        }
        MIGRATOR.run(&write).await.map_err(Error::internal)?;

        let read = SqlitePoolOptions::new()
            .max_connections(opts.read_connections)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(base_options(path, opts).read_only(true))
            .await?;

        restrict_to_owner(path.as_std_path());
        tracing::info!(%path, "database ready");
        Ok(Self { read, write, shared: Shared { settings: Default::default(), secrets }.into() })
    }

    pub async fn close(&self) {
        self.read.close().await;
        self.write.close().await;
    }
}

/// Limit a database file, and its WAL companions, to the account that owns it. The database
/// holds password hashes, API tokens and TLS private keys, so no other local account should be
/// able to read it or a copy of it. Best effort: a failure is logged and startup continues.
pub fn restrict_to_owner(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for suffix in ["", "-wal", "-shm"] {
            let mut file = path.as_os_str().to_owned();
            file.push(suffix);
            match std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    tracing::warn!(%error, file = %file.to_string_lossy(), "could not restrict database permissions");
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn base_options(path: &Utf8Path, opts: &DbOptions) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5))
        .pragma("temp_store", "MEMORY")
        .pragma("cache_size", format!("-{}", opts.cache_kib))
}

async fn has_pending_migrations(pool: &SqlitePool) -> Result<bool> {
    let table_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(pool)
    .await?;
    let applied: Vec<i64> = if table_exists {
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success = 1")
            .fetch_all(pool)
            .await?
    } else {
        Vec::new()
    };
    Ok(MIGRATOR.iter().any(|m| !applied.contains(&m.version)))
}

/// Builds made on Windows used to check migrations out with CRLF line endings, the others
/// with LF, and sqlx's checksum is over the exact bytes: a database migrated by one would not
/// start with the other ("migration N was previously applied but has been modified"). A stored
/// checksum of the same migration with other line endings is replaced with this build's.
async fn adopt_line_ending_checksums(pool: &SqlitePool) -> Result<()> {
    let table_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(pool)
    .await?;
    if !table_exists {
        return Ok(());
    }
    let stored: Vec<(i64, Vec<u8>)> =
        sqlx::query_as("SELECT version, checksum FROM _sqlx_migrations").fetch_all(pool).await?;
    let mut adopted = Vec::new();
    for migration in MIGRATOR.iter() {
        let Some((_, have)) = stored.iter().find(|(v, _)| *v == migration.version) else {
            continue;
        };
        if have.as_slice() != &*migration.checksum
            && same_but_line_endings(migration.sql.as_str(), have)
        {
            sqlx::query("UPDATE _sqlx_migrations SET checksum = ? WHERE version = ?")
                .bind(&*migration.checksum)
                .bind(migration.version)
                .execute(pool)
                .await?;
            adopted.push(migration.version);
        }
    }
    if !adopted.is_empty() {
        tracing::info!(versions = ?adopted, "migrations recorded with other line endings; checksums updated");
    }
    Ok(())
}

/// Whether checksum is sqlx's checksum of sql with LF or with CRLF line endings.
fn same_but_line_endings(sql: &str, checksum: &[u8]) -> bool {
    let lf = sql.replace("\r\n", "\n");
    let crlf = lf.replace('\n', "\r\n");
    [lf, crlf].iter().any(|text| Sha384::digest(text.as_bytes()).as_slice() == checksum)
}

async fn backup_before_migrate(pool: &SqlitePool, db_path: &Utf8Path) -> Result<Utf8PathBuf> {
    let dir = db_path.parent().unwrap_or(Utf8Path::new(".")).join("backups");
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(format!("pre-migrate-{}.db", mbl_core::time::now_ms()));
    sqlx::query("VACUUM INTO ?").bind(target.as_str()).execute(pool).await?;
    restrict_to_owner(target.as_std_path());
    tracing::info!(backup = %target, "backed up database before migrating");
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_with_other_line_endings_are_the_same_migration() {
        let crlf = Sha384::digest(b"CREATE TABLE a (x);\r\nCREATE TABLE b (y);\r\n");
        let lf = Sha384::digest(b"CREATE TABLE a (x);\nCREATE TABLE b (y);\n");
        let sql = "CREATE TABLE a (x);\nCREATE TABLE b (y);\n";
        assert!(same_but_line_endings(sql, &crlf));
        assert!(same_but_line_endings(sql, &lf));
        assert!(same_but_line_endings(&sql.replace('\n', "\r\n"), &lf));
        let other = Sha384::digest(b"CREATE TABLE a (z);\n");
        assert!(!same_but_line_endings(sql, &other));
    }

    #[tokio::test]
    async fn a_database_migrated_with_other_line_endings_opens() {
        let dir = std::env::temp_dir().join(format!("mbl-crlf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        let Ok(path) = Utf8PathBuf::from_path_buf(dir.join("mbl.db")) else { return };
        let _ = std::fs::remove_file(&path);
        let db = Db::connect(&path, &DbOptions::default()).await.map_err(|e| e.to_string());
        assert!(db.is_ok(), "{db:?}");
        let Ok(db) = db else { return };
        // Record every migration as a build with the other line endings would have.
        for migration in MIGRATOR.iter() {
            let sql = migration.sql.as_str();
            let other = if sql.contains("\r\n") {
                sql.replace("\r\n", "\n")
            } else {
                sql.replace('\n', "\r\n")
            };
            let done = sqlx::query("UPDATE _sqlx_migrations SET checksum = ? WHERE version = ?")
                .bind(Sha384::digest(other.as_bytes()).to_vec())
                .bind(migration.version)
                .execute(&db.write)
                .await;
            assert!(done.is_ok());
        }
        db.close().await;
        let again = Db::connect(&path, &DbOptions::default()).await.map_err(|e| e.to_string());
        assert!(again.is_ok(), "{again:?}");
        if let Ok(db) = again {
            db.close().await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_scales_with_memory() {
        let gib = 1024 * 1024 * 1024;
        assert_eq!(DbOptions::for_memory(Some(2 * gib), 4).cache_kib, 8 * 1024);
        assert_eq!(DbOptions::for_memory(Some(8 * gib), 4).cache_kib, 32 * 1024);
        assert_eq!(DbOptions::for_memory(Some(64 * gib), 4).cache_kib, 64 * 1024);
        assert_eq!(DbOptions::for_memory(None, 1).read_connections, 2);
    }
}
