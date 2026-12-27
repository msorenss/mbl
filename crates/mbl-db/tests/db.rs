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

/// One of each kind of stored secret, saved the way the server does it.
async fn save_secrets(db: &Db, user: mbl_core::UserId) {
    use mbl_db::repo::{friends, nodes, plugin_configs, rating_sync, spotify, trakt, webhooks};
    let settings = SettingsRepo::new(db.clone());
    settings.set("smtp_password", "plain-mail").await.unwrap();
    settings
        .set_many(&[("tls_key_pem", "plain-tls"), ("frigate_password", "plain-camera")])
        .await
        .unwrap();
    settings.set("oidc_providers", r#"[{"clientSecret":"plain-sso"}]"#).await.unwrap();
    settings.set("smtp_host", "mail.example.com").await.unwrap();
    trakt::save_account(
        db,
        &trakt::TraktAccount {
            user_id: user,
            access_token: "plain-trakt-a".into(),
            refresh_token: "plain-trakt-r".into(),
            expires_at: 1,
            username: None,
            connected_at: 1,
            last_sync_at: None,
            last_error: None,
        },
    )
    .await
    .unwrap();
    spotify::save_account(
        db,
        &spotify::SpotifyAccount {
            user_id: user,
            spotify_id: "s".into(),
            display_name: None,
            access_token: "plain-spotify-old".into(),
            refresh_token: "plain-spotify-old".into(),
            expires_at: 1,
            authorized_at: 1,
            scopes: String::new(),
        },
    )
    .await
    .unwrap();
    assert!(spotify::renew(db, user, "plain-spotify-a", "plain-spotify-r", 2).await.unwrap());
    let mut tmdb = rating_sync::TmdbAccount::new(user);
    tmdb.session_id = Some("plain-tmdb".into());
    tmdb.account_id = Some(1);
    rating_sync::save_tmdb_account(db, &tmdb).await.unwrap();
    rating_sync::save_mdblist_account(
        db,
        &rating_sync::MdbListAccount {
            user_id: user,
            api_key: "plain-mdblist".into(),
            username: None,
            sync_history: true,
            scrobble: true,
            connected_at: 1,
            last_sync_at: None,
            last_error: None,
        },
    )
    .await
    .unwrap();
    friends::save_server(db, user, "Friend", "https://f.example.com", "plain-friend", 1)
        .await
        .unwrap();
    webhooks::create_webhook(db, "https://h.example.com", "Hook", &[], Some("plain-hook"))
        .await
        .unwrap();
    nodes::register_node(db, "Node", "http://n", b"hash", &Default::default(), "plain-node")
        .await
        .unwrap();
    plugin_configs::upsert_plugin_config(
        db,
        "org.example",
        "Example",
        true,
        &serde_json::json!({ "apiKey": "plain-plugin" }),
    )
    .await
    .unwrap();
}

/// What the server reads back of [`save_secrets`]; nothing when the key does not fit.
async fn read_secrets(db: &Db, user: mbl_core::UserId) -> Vec<String> {
    use mbl_db::repo::{friends, nodes, plugin_configs, rating_sync, spotify, trakt, webhooks};
    let settings = SettingsRepo::new(db.clone());
    let mut found = Vec::new();
    for key in ["smtp_password", "tls_key_pem", "frigate_password", "oidc_providers"] {
        found.extend(settings.get(key).await.unwrap());
    }
    let one = trakt::account_for(db, user).await.unwrap();
    assert_eq!(one.iter().cloned().collect::<Vec<_>>(), trakt::all_accounts(db).await.unwrap());
    found.extend(one.into_iter().flat_map(|a| [a.access_token, a.refresh_token]));
    let spotify = spotify::account(db, user).await.unwrap();
    found.extend(spotify.into_iter().flat_map(|a| [a.access_token, a.refresh_token]));
    let tmdb = rating_sync::tmdb_account(db, user).await.unwrap().unwrap().session_id;
    assert_eq!(rating_sync::tmdb_connected(db).await.unwrap().len(), tmdb.iter().count());
    found.extend(tmdb);
    let mdblist = rating_sync::mdblist_account(db, user).await.unwrap();
    assert_eq!(rating_sync::mdblist_accounts(db).await.unwrap().len(), mdblist.iter().count());
    found.extend(mdblist.map(|a| a.api_key));
    found.extend(friends::servers(db, user).await.unwrap().into_iter().map(|s| s.token));
    found.extend(webhooks::list_webhooks(db).await.unwrap().into_iter().filter_map(|w| w.secret));
    found.extend(nodes::node_stream_secret(db, mbl_core::NodeId(1)).await.unwrap());
    let plugin = plugin_configs::get_plugin_config(db, "org.example").await.unwrap();
    let all = plugin_configs::list_plugin_configs(db).await.unwrap();
    assert_eq!(all.len(), plugin.iter().count());
    found.extend(plugin.map(|p| p.settings));
    found
}

const PLACES: [(&str, &str, &str); 13] = [
    ("settings", "value", "key = 'smtp_password'"),
    ("settings", "value", "key = 'tls_key_pem'"),
    ("settings", "value", "key = 'oidc_providers'"),
    ("trakt_accounts", "access_token", "1"),
    ("trakt_accounts", "refresh_token", "1"),
    ("spotify_accounts", "access_token", "1"),
    ("spotify_accounts", "refresh_token", "1"),
    ("tmdb_accounts", "session_id", "1"),
    ("mdblist_accounts", "api_key", "1"),
    ("friend_servers", "token", "1"),
    ("webhooks", "secret", "1"),
    ("remote_nodes", "stream_secret", "1"),
    ("plugin_configs", "settings", "1"),
];

#[tokio::test]
async fn stored_passwords_and_keys_are_never_plain_text_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir);
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    let user = add_user(&db, "anna").await;
    save_secrets(&db, user).await;
    assert!(!on_disk(dir.path(), "plain-"), "a secret was saved as plain text");
    assert!(on_disk(dir.path(), "mail.example.com"), "ordinary settings stay readable");
    let saved = read_secrets(&db, user).await;
    assert_eq!(saved.len(), 14, "{saved:?}");
    assert!(saved.iter().all(|s| s.contains("plain-")), "{saved:?}");

    // As an older version left them. A key may look a little like an encrypted value.
    for (table, column, row) in PLACES {
        let old = if table == "plugin_configs" { "{\"k\":\"older-1\"}" } else { "v1.0-older-1" };
        let done = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET {column} = ? WHERE {row}"
        )))
        .bind(old)
        .execute(&db.write)
        .await
        .unwrap();
        assert_eq!(done.rows_affected(), 1, "{table}.{column}");
    }
    db.close().await;
    assert!(on_disk(dir.path(), "older-1"));

    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    assert!(!on_disk(dir.path(), "older-1"), "the plain text is still in a file");
    let read = read_secrets(&db, user).await;
    assert_eq!(read.iter().filter(|s| s.contains("older-1")).count(), 13, "{read:?}");
    db.close().await;
}

#[tokio::test]
async fn without_the_right_key_services_are_off_and_can_be_set_up_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir);
    let key = dir.path().join(mbl_db::KEY_FILE);
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    let user = add_user(&db, "anna").await;
    save_secrets(&db, user).await;
    db.close().await;
    let right = std::fs::read(&key).unwrap();

    // Another database's key, and none at all: a new one is made, as no account depends on it.
    for wrong in [Some(vec![7u8; 32]), None] {
        match &wrong {
            Some(bytes) => std::fs::write(&key, bytes).unwrap(),
            None => std::fs::remove_file(&key).unwrap(),
        }
        let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
        assert_eq!(read_secrets(&db, user).await, Vec::<String>::new());
        let settings = SettingsRepo::new(db.clone());
        assert_eq!(settings.get("smtp_host").await.unwrap().unwrap(), "mail.example.com");
        settings.set("mqtt_password", "new").await.unwrap();
        db.close().await;
        let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
        let settings = SettingsRepo::new(db.clone());
        assert_eq!(settings.get("mqtt_password").await.unwrap().unwrap(), "new");
        db.close().await;
    }

    // With the right file back everything is there again.
    std::fs::write(&key, &right).unwrap();
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    assert_eq!(read_secrets(&db, user).await.len(), 14);
    db.close().await;
}

#[tokio::test]
async fn a_stored_secret_cannot_be_moved_to_another_setting() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::connect(&temp_db_path(&dir), &DbOptions::default()).await.unwrap();
    let settings = SettingsRepo::new(db.clone());
    settings.set("smtp_password", "mail").await.unwrap();
    sqlx::query(
        "INSERT INTO settings (key, value) SELECT 'mqtt_password', value FROM settings
         WHERE key = 'smtp_password'",
    )
    .execute(&db.write)
    .await
    .unwrap();
    assert_eq!(settings.get("mqtt_password").await.unwrap(), None);
}
