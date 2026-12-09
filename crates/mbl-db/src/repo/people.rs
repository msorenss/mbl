//! People (cast and crew) and their stored photos.

use mbl_core::Result;

use crate::Db;

/// A person's photo address and what MBL has stored for it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PersonPhoto {
    pub thumb_url: Option<String>,
    pub photo_hash: Option<String>,
    pub photo_source: Option<String>,
}

/// The person's photo fields, or `None` when there is no such person.
pub async fn photo(db: &Db, person: i64) -> Result<Option<PersonPhoto>> {
    Ok(sqlx::query_as("SELECT thumb_url, photo_hash, photo_source FROM people WHERE id = ?")
        .bind(person)
        .fetch_optional(&db.read)
        .await?)
}

/// Libraries with an item the person is credited in.
pub async fn libraries(db: &Db, person: i64) -> Result<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT i.library_id FROM item_people ip
         JOIN media_items i ON i.id = ip.item_id WHERE ip.person_id = ?",
    )
    .bind(person)
    .fetch_all(&db.read)
    .await?)
}

/// Records the stored original for the photo fetched from `source`.
pub async fn set_photo(db: &Db, person: i64, hash: &str, source: &str) -> Result<()> {
    sqlx::query("UPDATE people SET photo_hash = ?, photo_source = ? WHERE id = ?")
        .bind(hash)
        .bind(source)
        .bind(person)
        .execute(&db.write)
        .await?;
    Ok(())
}
