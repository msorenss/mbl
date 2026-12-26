#![allow(clippy::unwrap_used)]

use camino::Utf8PathBuf;
use mbl_db::repo::settings::SettingsRepo;
use mbl_db::repo::{access, invites};
use mbl_db::{Db, DbOptions};

fn temp_db_path(dir: &tempfile::TempDir) -> Utf8PathBuf {
    Utf8PathBuf::from_path_buf(dir.path().join("mbl.db")).unwrap()
}

async fn table_exists(db: &Db, name: &str) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = ?)")
        .bind(name)
        .fetch_one(&db.read)
        .await
        .unwrap()
}

#[tokio::test]
async fn creates_database_and_applies_migrations() {
    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir);
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();

    assert!(path.exists());
    for table in ["users", "media_items", "media_parts", "jobs", "settings", "items_fts"] {
        assert!(table_exists(&db, table).await, "missing table {table}");
    }
    assert!(!dir.path().join("backups").exists(), "fresh DB must not be backed up");
}

#[tokio::test]
async fn pragmas_are_applied() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::connect(&temp_db_path(&dir), &DbOptions { cache_kib: 4096, read_connections: 2 })
        .await
        .unwrap();

    let mode: String =
        sqlx::query_scalar("PRAGMA journal_mode").fetch_one(&db.write).await.unwrap();
    assert_eq!(mode, "wal");
    let fk: i64 = sqlx::query_scalar("PRAGMA foreign_keys").fetch_one(&db.read).await.unwrap();
    assert_eq!(fk, 1);
    let cache: i64 = sqlx::query_scalar("PRAGMA cache_size").fetch_one(&db.read).await.unwrap();
    assert_eq!(cache, -4096);
    let busy: i64 = sqlx::query_scalar("PRAGMA busy_timeout").fetch_one(&db.write).await.unwrap();
    assert_eq!(busy, 5000);
}

#[tokio::test]
async fn read_pool_is_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::connect(&temp_db_path(&dir), &DbOptions::default()).await.unwrap();
    let res =
        sqlx::query("INSERT INTO settings (key, value) VALUES ('a', 'b')").execute(&db.read).await;
    assert!(res.is_err());
}

#[tokio::test]
async fn settings_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::connect(&temp_db_path(&dir), &DbOptions::default()).await.unwrap();
    let settings = SettingsRepo::new(db);

    assert_eq!(settings.get("theme").await.unwrap(), None);
    settings.set("theme", "dark").await.unwrap();
    settings.set("theme", "oled").await.unwrap();
    assert_eq!(settings.get("theme").await.unwrap().as_deref(), Some("oled"));
    assert!(settings.delete("theme").await.unwrap());
    assert!(!settings.delete("theme").await.unwrap());
}

#[tokio::test]
async fn concurrent_reads_and_writes() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::connect(&temp_db_path(&dir), &DbOptions::default()).await.unwrap();
    let settings = SettingsRepo::new(db);

    let mut tasks = Vec::new();
    for w in 0..4 {
        let s = settings.clone();
        tasks.push(tokio::spawn(async move {
            for i in 0..50 {
                s.set(&format!("w{w}-{i}"), "v").await.unwrap();
            }
        }));
    }
    for _ in 0..4 {
        let s = settings.clone();
        tasks.push(tokio::spawn(async move {
            for i in 0..50 {
                let _ = s.get(&format!("w0-{i}")).await.unwrap();
            }
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    assert_eq!(settings.get("w3-49").await.unwrap().as_deref(), Some("v"));
}

#[tokio::test]
async fn existing_unmigrated_db_is_backed_up_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir);

    // Simulate an older database that predates the pending migrations.
    let opts = sqlx::sqlite::SqliteConnectOptions::new().filename(&path).create_if_missing(true);
    let pool = sqlx::SqlitePool::connect_with(opts).await.unwrap();
    sqlx::query("CREATE TABLE legacy (id INTEGER)").execute(&pool).await.unwrap();
    pool.close().await;

    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    db.close().await;
    let backups = || std::fs::read_dir(dir.path().join("backups")).unwrap().count();
    assert_eq!(backups(), 1);

    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    db.close().await;
    assert_eq!(backups(), 1, "no backup when nothing is pending");
}

#[tokio::test]
async fn invitation_redemption_is_atomic_and_failed_creation_does_not_consume_it() {
    use mbl_db::repo::users::{NewUser, UsersRepo};
    let dir = tempfile::tempdir().unwrap();
    let db = Db::connect(&temp_db_path(&dir), &DbOptions::default()).await.unwrap();
    let now = mbl_core::time::now_ms();
    let users = UsersRepo::new(db.clone());
    let admin = users
        .insert(
            &NewUser {
                username: "admin",
                display_name: "Admin",
                password_hash: "test",
                is_admin: true,
            },
            now,
        )
        .await
        .unwrap();
    let library: i64 = sqlx::query_scalar(
        "INSERT INTO libraries (name, kind, created_at) VALUES ('Movies', 'movie', ?) RETURNING id",
    )
    .bind(now)
    .fetch_one(&db.write)
    .await
    .unwrap();
    invites::create_invite(
        &db,
        "single-use",
        admin,
        &[mbl_core::LibraryId(library)],
        Some("PG"),
        now + 60_000,
    )
    .await
    .unwrap();
    // A username collision rolls back the transaction, leaving the link usable.
    let duplicate = NewUser {
        username: "admin",
        display_name: "Duplicate",
        password_hash: "test",
        is_admin: false,
    };
    assert!(invites::register_with_invite(&db, "single-use", &duplicate, now).await.is_err());
    assert!(
        invites::get_invite_by_code(&db, "single-use").await.unwrap().unwrap().used_at.is_none()
    );
    let alice = NewUser {
        username: "alice",
        display_name: "Alice",
        password_hash: "test",
        is_admin: false,
    };
    let bob =
        NewUser { username: "bob", display_name: "Bob", password_hash: "test", is_admin: false };
    let (a, b) = tokio::join!(
        invites::register_with_invite(&db, "single-use", &alice, now),
        invites::register_with_invite(&db, "single-use", &bob, now)
    );
    assert_ne!(a.is_ok(), b.is_ok(), "redemptions: {a:?}, {b:?}");
    let winner = a.or(b).unwrap();
    let total: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM users").fetch_one(&db.read).await.unwrap();
    assert_eq!(total, 2);
    let security = access::get_user_security_info(&db, winner).await.unwrap().unwrap();
    assert_eq!(security.content_rating_ceiling.as_deref(), Some("PG"));
    assert_eq!(security.library_ids, vec![mbl_core::LibraryId(library)]);
    assert_eq!(
        invites::get_invite_by_code(&db, "single-use").await.unwrap().unwrap().used_by,
        Some(winner)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn database_files_are_readable_by_their_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir);
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    SettingsRepo::new(db.clone()).set("tls_key_pem", "secret").await.unwrap();

    let mut checked = 0;
    for entry in std::fs::read_dir(dir.path()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            let mode = entry.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{:?}", entry.file_name());
            checked += 1;
        }
    }
    assert!(checked >= 1);

    // A database that was world-readable before the upgrade is tightened on the next start.
    db.close().await;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    db.close().await;
}

#[tokio::test]
async fn settings_are_cached_and_every_write_is_seen() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::connect(&temp_db_path(&dir), &DbOptions::default()).await.unwrap();
    let (a, b) = (SettingsRepo::new(db.clone()), SettingsRepo::new(db.clone()));
    assert_eq!(a.get("k").await.unwrap(), None);
    b.set("k", "1").await.unwrap();
    assert_eq!(a.get("k").await.unwrap().as_deref(), Some("1"));
    b.set_many(&[("k", "2"), ("j", "x")]).await.unwrap();
    assert_eq!(a.get("k").await.unwrap().as_deref(), Some("2"));
    assert_eq!(a.get("j").await.unwrap().as_deref(), Some("x"));
    assert!(b.delete("k").await.unwrap());
    assert_eq!(a.get("k").await.unwrap(), None);
    // Served from memory: a value changed behind the repo's back is not read again.
    sqlx::query("UPDATE settings SET value = 'raw' WHERE key = 'j'")
        .execute(&db.write)
        .await
        .unwrap();
    assert_eq!(a.get("j").await.unwrap().as_deref(), Some("x"));
}

async fn add_user(db: &Db, name: &str) -> mbl_core::UserId {
    let id = sqlx::query(
        "INSERT INTO users (username, display_name, password_hash, is_admin, created_at) \
         VALUES (?, ?, 'x', 0, 0)",
    )
    .bind(name)
    .bind(name)
    .execute(&db.write)
    .await
    .unwrap()
    .last_insert_rowid();
    mbl_core::UserId(id)
}

/// Whether the text is anywhere in a file of the folder, backups included.
fn on_disk(dir: &std::path::Path, text: &str) -> bool {
    std::fs::read_dir(dir).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        if path.is_dir() {
            return on_disk(&path, text);
        }
        std::fs::read(&path).unwrap().windows(text.len()).any(|w| w == text.as_bytes())
    })
}

#[tokio::test]
async fn plain_two_factor_secrets_are_encrypted_when_the_server_starts() {
    const SECRET: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";
    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir);
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    let user = add_user(&db, "anna").await;
    sqlx::query("UPDATE users SET totp_secret = ?, totp_enabled = 1")
        .bind(SECRET)
        .execute(&db.write)
        .await
        .unwrap();
    // As from an older version: there is no key yet.
    db.close().await;
    std::fs::remove_file(dir.path().join(mbl_db::KEY_FILE)).unwrap();
    assert!(on_disk(dir.path(), SECRET));

    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    let read = access::get_user_totp(&db, user).await.unwrap().unwrap();
    assert_eq!(read, (Some(SECRET.to_owned()), true));
    let backup = dir.path().join("copy.db");
    mbl_db::repo::maintenance::backup_into(&db, backup.to_str().unwrap()).await.unwrap();
    db.close().await;
    assert!(!on_disk(dir.path(), SECRET), "the plain text is still in a file");

    // The same key is used the next time.
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    assert_eq!(access::get_user_totp(&db, user).await.unwrap().unwrap().0.unwrap(), SECRET);
}

#[tokio::test]
async fn the_backup_before_a_migration_has_no_plain_two_factor_secret() {
    const SECRET: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";
    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir);
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    add_user(&db, "anna").await;
    sqlx::query("UPDATE users SET totp_secret = ?").bind(SECRET).execute(&db.write).await.unwrap();
    // A migration is waiting. Running it twice may fail; only the backup matters here.
    sqlx::query(
        "DELETE FROM _sqlx_migrations WHERE version = (SELECT MAX(version) FROM _sqlx_migrations)",
    )
    .execute(&db.write)
    .await
    .unwrap();
    db.close().await;
    if let Ok(db) = Db::connect(&path, &DbOptions::default()).await {
        db.close().await;
    }
    let backups = dir.path().join("backups");
    assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 1);
    assert!(!on_disk(&backups, SECRET));
}

#[tokio::test]
async fn two_factor_secrets_need_their_own_key_and_account() {
    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir);
    let key = dir.path().join(mbl_db::KEY_FILE);
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    let (anna, bo) = (add_user(&db, "anna").await, add_user(&db, "bo").await);
    access::set_user_totp(&db, anna, Some("ANNA"), true).await.unwrap();
    // Copied to another account it is of no use.
    sqlx::query("UPDATE users SET totp_secret = (SELECT totp_secret FROM users WHERE id = ?1) WHERE id = ?2")
        .bind(anna.0)
        .bind(bo.0)
        .execute(&db.write)
        .await
        .unwrap();
    assert!(access::get_user_totp(&db, bo).await.is_err());
    db.close().await;

    let right = std::fs::read(&key).unwrap();
    for wrong in [None, Some(vec![7u8; 32]), Some(b"short".to_vec())] {
        match &wrong {
            None => std::fs::remove_file(&key).unwrap(),
            Some(bytes) => std::fs::write(&key, bytes).unwrap(),
        }
        let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
        let read = access::get_user_totp(&db, anna).await;
        assert!(matches!(read, Err(mbl_core::Error::Unavailable(_))), "{read:?}");
        assert!(access::has_user_totp(&db, anna).await.unwrap());
        db.close().await;
        // The file is left as it was, so that the right one can be put back.
        assert_eq!(std::fs::read(&key).ok(), wrong);
    }
    std::fs::write(&key, &right).unwrap();
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    assert_eq!(access::get_user_totp(&db, anna).await.unwrap().unwrap().0.unwrap(), "ANNA");

    // With nothing left that depends on a lost key, a new one is made.
    access::set_user_totp(&db, anna, None, false).await.unwrap();
    db.close().await;
    std::fs::remove_file(&key).unwrap();
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    assert!(access::begin_user_totp_setup(&db, anna, "NEW").await.unwrap());
    assert_eq!(access::get_user_totp(&db, anna).await.unwrap().unwrap().0.unwrap(), "NEW");
    assert_ne!(std::fs::read(&key).unwrap(), right);
}
