//! Reading books in the browser: the table of contents, pages of comics, the documents of an
//! EPUB, the PDF itself and each person's place in the book.

use mbl_books::{BookFormat, SpineItem, TocEntry};
use mbl_core::{Actor, Error, ItemId, MediaKind, Result};
use mbl_db::Db;
use mbl_db::repo::books as repo;
use mbl_db::repo::items::{ItemFilter, ItemSummary};
use mbl_db::repo::media;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::stream::{ResolvedPart, StreamService};

/// What the reader needs to open a book.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookManifest {
    pub item_id: ItemId,
    pub title: String,
    pub format: BookFormat,
    /// Pages of a PDF or comic.
    pub pages: Option<u32>,
    pub toc: Vec<TocEntry>,
    /// EPUB documents in reading order; fetch each from `…/resource/{href}`.
    pub spine: Vec<SpineItem>,
    pub progress: Option<ReadingProgress>,
}

pub use mbl_db::repo::books::ReadingProgress;

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SaveReadingProgress {
    pub locator: String,
    pub progress: f64,
    #[serde(default)]
    pub finished: Option<bool>,
}

/// A book being read, for "Continue reading".
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadingItem {
    pub item: ItemSummary,
    pub progress: f64,
    pub updated_at: i64,
}

#[derive(Clone)]
pub struct BookService {
    db: Db,
    stream: StreamService,
}

impl std::fmt::Debug for BookService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BookService").finish_non_exhaustive()
    }
}

fn book_error(e: mbl_books::BookError) -> Error {
    match e {
        mbl_books::BookError::Io(_) | mbl_books::BookError::Entry(_) => Error::NotFound,
        other => Error::Validation(other.to_string()),
    }
}

impl BookService {
    pub fn new(db: Db, stream: StreamService) -> Self {
        Self { db, stream }
    }

    /// The book's file, checked against the viewer's libraries and age limit.
    pub async fn part(&self, actor: &Actor, item: ItemId) -> Result<(ResolvedPart, BookFormat)> {
        let kind = repo::kind_and_title(&self.db, item).await?.map(|(k, _)| k);
        if kind != Some(MediaKind::Book) {
            return Err(Error::NotFound);
        }
        let first = media::parts_for_item(&self.db, item)
            .await?
            .into_iter()
            .find(|p| p.missing_since.is_none())
            .ok_or(Error::NotFound)?;
        let part = self.stream.resolve_part(actor, first.id).await?;
        if part.path.to_str().is_some_and(|p| p.starts_with("mblnode://")) {
            return Err(Error::Unavailable("books on storage nodes cannot be read yet".into()));
        }
        let format = BookFormat::from_path(&part.path).ok_or(Error::NotFound)?;
        Ok((part, format))
    }

    pub async fn manifest(&self, actor: &Actor, item: ItemId) -> Result<BookManifest> {
        let (part, format) = self.part(actor, item).await?;
        let title = repo::kind_and_title(&self.db, item).await?.map(|(_, t)| t).unwrap_or_default();
        let path = part.path.clone();
        let (pages, toc, spine) = tokio::task::spawn_blocking(move || match format {
            BookFormat::Epub => {
                let book = mbl_books::epub_book(&path)?;
                Ok::<_, mbl_books::BookError>((None, book.toc, book.spine))
            }
            BookFormat::Cbz => {
                let pages = mbl_books::comic_pages(&path)?;
                Ok((u32::try_from(pages.len()).ok(), Vec::new(), Vec::new()))
            }
            BookFormat::Pdf => {
                let info = mbl_books::inspect(&path)?;
                Ok((info.pages, info.toc, Vec::new()))
            }
        })
        .await
        .map_err(Error::internal)?
        .map_err(book_error)?;
        let progress = self.progress(actor, item).await?;
        Ok(BookManifest { item_id: item, title, format, pages, toc, spine, progress })
    }

    /// Page `index` (from 0) of a comic: the image and its content type.
    pub async fn page(
        &self,
        actor: &Actor,
        item: ItemId,
        index: usize,
    ) -> Result<(Vec<u8>, &'static str)> {
        let (part, format) = self.part(actor, item).await?;
        if format != BookFormat::Cbz {
            return Err(Error::NotFound);
        }
        tokio::task::spawn_blocking(move || {
            let pages = mbl_books::comic_pages(&part.path).map_err(book_error)?;
            let name = pages.get(index).ok_or(Error::NotFound)?;
            let bytes = mbl_books::read_entry(&part.path, name, mbl_books::MAX_ENTRY)
                .map_err(book_error)?;
            Ok((bytes, mbl_books::content_type(name)))
        })
        .await
        .map_err(Error::internal)?
    }

    /// A file inside an EPUB (a document, stylesheet, picture or font).
    pub async fn resource(
        &self,
        actor: &Actor,
        item: ItemId,
        name: &str,
    ) -> Result<(Vec<u8>, &'static str)> {
        let (part, format) = self.part(actor, item).await?;
        if format != BookFormat::Epub
            || name.is_empty()
            || name.len() > 1024
            || name.starts_with('/')
            || name.split('/').any(|c| c == ".." || c.is_empty())
        {
            return Err(Error::NotFound);
        }
        let name = name.to_owned();
        tokio::task::spawn_blocking(move || {
            let bytes = mbl_books::read_entry(&part.path, &name, mbl_books::MAX_ENTRY)
                .map_err(book_error)?;
            Ok((bytes, mbl_books::content_type(&name)))
        })
        .await
        .map_err(Error::internal)?
    }

    pub async fn progress(&self, actor: &Actor, item: ItemId) -> Result<Option<ReadingProgress>> {
        repo::progress(&self.db, actor.user_id, item).await
    }

    pub async fn save_progress(
        &self,
        actor: &Actor,
        item: ItemId,
        body: SaveReadingProgress,
    ) -> Result<ReadingProgress> {
        if body.locator.chars().count() > 2000 {
            return Err(Error::Validation("the position is too long".into()));
        }
        if !body.progress.is_finite() || !(0.0..=1.0).contains(&body.progress) {
            return Err(Error::Validation("progress must be between 0 and 1".into()));
        }
        // Only someone who can open the book may keep a place in it.
        self.part(actor, item).await?;
        let finished = body.finished.unwrap_or(body.progress >= 0.995);
        let now = mbl_core::time::now_ms();
        let value = ReadingProgress {
            locator: body.locator,
            progress: body.progress,
            finished,
            updated_at: now,
        };
        repo::save_progress(&self.db, actor.user_id, item, &value).await?;
        Ok(value)
    }

    /// Books the viewer has started and not finished, latest first.
    pub async fn continue_reading(&self, actor: &Actor, limit: u32) -> Result<Vec<ReadingItem>> {
        let rows = repo::unfinished(&self.db, actor.user_id).await?;
        let ids: Vec<ItemId> = rows.iter().map(|r| r.0).collect();
        let found =
            mbl_db::repo::items::summaries_by_id(&self.db, &ItemFilter::for_user(actor), &ids)
                .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(id, progress, updated_at)| {
                let item = found.iter().find(|s| s.id == id)?.clone();
                Some(ReadingItem { item, progress, updated_at })
            })
            .take(limit as usize)
            .collect())
    }
}
