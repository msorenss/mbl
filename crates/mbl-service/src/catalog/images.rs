use std::path::PathBuf;

use async_trait::async_trait;
use mbl_core::{Actor, ArtworkId, Error, ItemId, Result};
use mbl_db::Db;
use mbl_db::repo::artwork::{self, Artwork};
use mbl_db::repo::people;
use mbl_images::ImageStore;
use mbl_jobs::{JobCtx, JobHandler, kinds};

#[derive(Debug, Clone)]
pub struct ImageFile {
    pub path: PathBuf,
    pub hash: String,
    pub width: u32,
    pub quality: u8,
    pub blurred: bool,
}

#[derive(Debug, Clone)]
pub struct ImageService {
    db: Db,
    store: ImageStore,
    /// Photo files already stored as originals: "path|size|mtime" → hash.
    photos: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>,
}

impl ImageService {
    pub fn new(db: Db, store: ImageStore) -> Self {
        Self { db, store, photos: Default::default() }
    }

    /// A resized JPEG of a photo file the caller has already been allowed to read (its
    /// part resolved with the caller's access). The file is read once per change.
    pub async fn photo_file(
        &self,
        path: &std::path::Path,
        width: u32,
        quality: u8,
    ) -> Result<ImageFile> {
        let meta = tokio::fs::metadata(path).await.map_err(|_| Error::NotFound)?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis());
        let key = format!("{}|{}|{mtime}", path.display(), meta.len());
        let known = self.photos.lock().ok().and_then(|m| m.get(&key).cloned());
        let hash = match known {
            Some(hash) => hash,
            None => {
                let source = format!("file:{}", path.display());
                let ing = self.store.ingest(&source).await.map_err(|_| Error::NotFound)?;
                if let Ok(mut m) = self.photos.lock() {
                    if m.len() > 20_000 {
                        m.clear();
                    }
                    m.insert(key, ing.hash.clone());
                }
                ing.hash
            }
        };
        let width = mbl_images::snap_width(width);
        let quality = quality.clamp(30, 95);
        let path = self.store.variant(&hash, width, quality).await?;
        Ok(ImageFile { path, hash, width, quality, blurred: false })
    }

    /// A resized JPEG of an artwork, downloading the original on first use.
    pub async fn get(
        &self,
        actor: &Actor,
        id: ArtworkId,
        width: u32,
        quality: u8,
    ) -> Result<ImageFile> {
        self.get_with_blur(actor, id, width, quality, false).await
    }

    /// Resized JPEG, optionally with server-side Gaussian blur for TV/ambient mode.
    pub async fn get_with_blur(
        &self,
        actor: &Actor,
        id: ArtworkId,
        width: u32,
        quality: u8,
        blur: bool,
    ) -> Result<ImageFile> {
        let art = artwork::get(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !actor.can_access_library(art.library_id) {
            return Err(Error::NotFound);
        }
        let hash = match &art.local_hash {
            Some(h) => h.clone(),
            None => self.ingest(&art).await?,
        };
        let width = mbl_images::snap_width(width);
        let quality = quality.clamp(30, 95);
        let path = if blur {
            self.store.blurred_variant(&hash, width, quality).await?
        } else {
            self.store.variant(&hash, width, quality).await?
        };
        Ok(ImageFile { path, hash, width, quality, blurred: blur })
    }

    async fn ingest(&self, art: &Artwork) -> Result<String> {
        let url = art.source_url.as_deref().ok_or(Error::NotFound)?;
        let ing = match url.strip_prefix("embedded:").filter(|p| crate::stream::is_node_path(p)) {
            // The picture inside a music file on a storage node.
            Some(path) => {
                let (_folder, copy) = crate::nodes::picture_source(&self.db, path).await?;
                self.store.ingest(&mbl_images::embedded_source(&copy.to_string_lossy())).await?
            }
            None => self.store.ingest(url).await?,
        };
        let palette = serde_json::to_string(&ing.palette).map_err(Error::internal)?;
        artwork::set_local(
            &self.db,
            art.id,
            &ing.hash,
            i64::from(ing.width),
            i64::from(ing.height),
            &ing.blurhash,
            &palette,
        )
        .await?;
        Ok(ing.hash)
    }

    /// A resized JPEG of a person's photo, fetched from TMDB once and then served from the
    /// cache. Only for people credited in a library `actor` may see; only TMDB photos.
    pub async fn person_photo(
        &self,
        actor: &Actor,
        person: i64,
        width: u32,
        quality: u8,
    ) -> Result<ImageFile> {
        let row = people::photo(&self.db, person).await?.ok_or(Error::NotFound)?;
        let libraries = people::libraries(&self.db, person).await?;
        if !libraries.iter().any(|l| actor.can_access_library(mbl_core::LibraryId(*l))) {
            return Err(Error::NotFound);
        }
        let source = row.thumb_url.as_deref().and_then(tmdb_photo).ok_or(Error::NotFound)?;
        let hash = match (&row.photo_hash, &row.photo_source) {
            (Some(hash), Some(from)) if *from == source => hash.clone(),
            _ => {
                // TMDB without the picture, or unreachable: no photo rather than an error page.
                let ing = self.store.ingest(&source).await.map_err(|e| {
                    tracing::warn!(person, url = %source, error = %e, "cast photo fetch failed");
                    Error::NotFound
                })?;
                people::set_photo(&self.db, person, &ing.hash, &source).await?;
                ing.hash
            }
        };
        let width = mbl_images::snap_width(width);
        let quality = quality.clamp(30, 95);
        let path = self.store.variant(&hash, width, quality).await?;
        Ok(ImageFile { path, hash, width, quality, blurred: false })
    }

    /// Download all pending artwork of an item and its descendants. Returns how many succeeded.
    pub async fn fetch_pending(&self, root: ItemId) -> Result<usize> {
        let mut ok = 0;
        for id in artwork::pending_for_tree(&self.db, root).await? {
            let Some(art) = artwork::get(&self.db, id).await? else { continue };
            match self.ingest(&art).await {
                Ok(_) => ok += 1,
                Err(e) => {
                    tracing::warn!(artwork_id = %id, url = ?art.source_url, error = %e, "artwork fetch failed")
                }
            }
        }
        Ok(ok)
    }
}

/// The address MBL fetches for a TMDB photo: TMDB's `h632` size (portrait photos are at most
/// 632 px tall there) instead of the original, which can be several megabytes. Anything that is
/// not a TMDB image address gives `None`, so the server never fetches addresses from NFO files.
fn tmdb_photo(url: &str) -> Option<String> {
    let path = url.strip_prefix("https://image.tmdb.org/t/p/")?;
    let (_size, file) = path.split_once('/')?;
    let ok = !file.is_empty()
        && !file.contains('/')
        && file.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    ok.then(|| format!("https://image.tmdb.org/t/p/h632/{file}"))
}

/// `artwork.fetch` job: payload `{"itemId": n}`.
pub struct ArtworkFetchHandler {
    pub images: ImageService,
}

#[async_trait]
impl JobHandler for ArtworkFetchHandler {
    fn kind(&self) -> &'static str {
        kinds::ARTWORK_FETCH
    }

    fn concurrency(&self, _: mbl_platform::PlatformProfile) -> usize {
        2
    }

    async fn run(&self, _ctx: JobCtx, payload: serde_json::Value) -> Result<()> {
        let id = payload["itemId"]
            .as_i64()
            .map(ItemId)
            .ok_or_else(|| Error::Validation("artwork.fetch without itemId".into()))?;
        self.images.fetch_pending(id).await.map(|_| ())
    }
}

#[cfg(test)]
mod photo_tests {
    use super::tmdb_photo;

    #[test]
    fn only_tmdb_photos_are_fetched_and_at_a_smaller_size() {
        assert_eq!(
            tmdb_photo("https://image.tmdb.org/t/p/original/abc_D-1.jpg").as_deref(),
            Some("https://image.tmdb.org/t/p/h632/abc_D-1.jpg")
        );
        assert!(tmdb_photo("http://image.tmdb.org/t/p/original/a.jpg").is_none());
        assert!(tmdb_photo("https://image.tmdb.org.evil/t/p/original/a.jpg").is_none());
        assert!(tmdb_photo("https://image.tmdb.org/t/p/original/../x.jpg").is_none());
        assert!(tmdb_photo("https://image.tmdb.org/t/p/original/a.jpg?x=1").is_none());
        assert!(tmdb_photo("file:/etc/passwd").is_none());
        assert!(tmdb_photo("http://192.168.1.1/al.jpg").is_none());
    }
}
