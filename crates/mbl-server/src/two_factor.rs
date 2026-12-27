//! `mbl-server disable-2fa <username>`: the way back in when the only administrator lost the
//! authenticator, or the key file beside the database is gone. Whoever can run it can already
//! read and change the database.

use anyhow::Context as _;
use mbl_db::repo::{access, email, users::UsersRepo};
use mbl_db::{Db, DbOptions};

use crate::config::{CliOverrides, Config};

/// Turns off the authenticator app and the codes by email for one account.
pub fn disable(overrides: &CliOverrides, username: &str) -> anyhow::Result<String> {
    let file = Config::load(overrides)?.paths().db_file;
    // Opening makes a new database when there is none, which here only means the wrong folder.
    std::fs::metadata(&file).with_context(|| {
        format!("no database at {file}; give the server's --config or --data-dir")
    })?;
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        let db = Db::connect(&file, &DbOptions::default()).await?;
        let user = UsersRepo::new(db.clone()).get_credentials(username.trim()).await?;
        let done = match user {
            Some((user, _)) => {
                access::set_user_totp(&db, user.id, None, false).await?;
                email::set_two_factor(&db, user.id, false).await?;
                Ok(format!("Two-factor sign-in is off for {}.", user.username))
            }
            None => Err(anyhow::anyhow!("there is no account named {}", username.trim())),
        };
        db.close().await;
        done
    })
}
