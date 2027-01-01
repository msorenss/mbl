use mbl_core::{Actor, Error, JobId, LibraryId, LibraryKind, Result, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::jobs::Job;
use mbl_db::repo::libraries::{LibrariesRepo, Library};
use mbl_jobs::{JobQueue, Priority, kinds};

use crate::blocking;
use crate::paths::{self, DirListing};

#[derive(Debug, Clone)]
pub struct CreateLibrary {
    pub name: String,
    pub kind: LibraryKind,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateLibrary {
    pub name: Option<String>,
    pub paths: Option<Vec<String>>,
    pub nfo_mode: Option<mbl_db::repo::metadata::NfoMode>,
    pub anime_metadata: Option<bool>,
    pub tvmaze_metadata: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct LibraryService {
    db: Db,
    repo: LibrariesRepo,
    jobs: JobQueue,
}

impl LibraryService {
    pub fn new(db: Db, jobs: JobQueue) -> Self {
        Self { repo: LibrariesRepo::new(db.clone()), db, jobs }
    }

    /// Every media file path in the libraries the viewer can see, missing ones included.
    pub async fn file_paths(&self, actor: &Actor) -> Result<Vec<String>> {
        let mut paths = Vec::new();
        for lib in self.list(actor).await? {
            if let Ok(parts) = mbl_db::repo::media::parts_for_library(&self.db, lib.id).await {
                paths.extend(parts.into_iter().map(|p| p.path));
            }
        }
        Ok(paths)
    }

    /// Queue a scan (deduplicated if one is already pending for this library).
    pub async fn scan(&self, actor: &Actor, id: LibraryId) -> Result<JobId> {
        actor.require_admin()?;
        self.repo.get(id).await?.ok_or(Error::NotFound)?;
        self.jobs.enqueue(kinds::LIBRARY_SCAN, &scan_payload(id), Priority::High).await
    }

    pub async fn scan_status(&self, actor: &Actor, id: LibraryId) -> Result<Option<Job>> {
        actor.require_admin()?;
        self.repo.get(id).await?.ok_or(Error::NotFound)?;
        self.jobs.latest_matching(kinds::LIBRARY_SCAN, &scan_payload(id)).await
    }

    /// Queue a metadata refresh for all items in a library.
    pub async fn refresh(&self, actor: &Actor, id: LibraryId) -> Result<JobId> {
        actor.require_admin()?;
        self.repo.get(id).await?.ok_or(Error::NotFound)?;
        self.jobs
            .enqueue(
                kinds::METADATA_REFRESH,
                &serde_json::json!({ "libraryId": id }),
                Priority::Normal,
            )
            .await
    }

    /// Libraries visible to the actor.
    pub async fn list(&self, actor: &Actor) -> Result<Vec<Library>> {
        let mut libs = self.repo.list().await?;
        libs.retain(|l| actor.can_access_library(l.id));
        Ok(libs)
    }

    pub async fn get(&self, actor: &Actor, id: LibraryId) -> Result<Library> {
        if !actor.can_access_library(id) {
            return Err(Error::NotFound);
        }
        self.repo.get(id).await?.ok_or(Error::NotFound)
    }

    pub async fn create(&self, actor: &Actor, input: CreateLibrary) -> Result<Library> {
        actor.require_admin()?;
        let name = library_name(&input.name)?;
        let roots = self.validate_roots(input.paths, None).await?;
        let id = self.repo.insert(&name, input.kind, &roots, now_ms()).await?;
        tracing::info!(library_id = %id, kind = ?input.kind, "library created");
        self.repo.get(id).await?.ok_or(Error::NotFound)
    }

    pub async fn update(
        &self,
        actor: &Actor,
        id: LibraryId,
        patch: UpdateLibrary,
    ) -> Result<Library> {
        actor.require_admin()?;
        let existing = self.repo.get(id).await?.ok_or(Error::NotFound)?;
        let managed = self.repo.is_dvr(id).await?;
        if patch.paths.as_ref().is_some_and(|paths| paths != &existing.paths) && managed {
            return Err(Error::Conflict(
                "The recording library's location is managed by DVR".into(),
            ));
        }
        let name = patch.name.as_deref().map(library_name).transpose()?;
        let roots = match patch.paths {
            Some(_) if managed => None,
            Some(mut p) => {
                // Folders on storage nodes are added and removed with their node.
                let on_node = |p: &String| p.starts_with(mbl_core::NODE_URI_SCHEME);
                let mut roots: Vec<String> =
                    existing.paths.iter().filter(|p| on_node(p)).cloned().collect();
                p.retain(|p| !on_node(p));
                if !p.is_empty() || roots.is_empty() {
                    roots.extend(self.validate_roots(p, Some(id)).await?);
                }
                Some(roots)
            }
            None => None,
        };
        if let Some(name) = name {
            self.repo.update_name(id, &name).await?;
        }
        if let Some(roots) = roots {
            self.repo.replace_paths(id, &roots).await?;
        }
        if let Some(mode) = patch.nfo_mode
            && mode != existing.nfo_mode
        {
            self.repo.set_nfo_mode(id, mode).await?;
            // The new mode applies to every title on the next match.
            self.jobs
                .enqueue(
                    kinds::METADATA_REFRESH,
                    &serde_json::json!({ "libraryId": id }),
                    Priority::Normal,
                )
                .await?;
        }
        if let Some(on) = patch.anime_metadata
            && on != existing.anime_metadata
        {
            self.repo.set_anime_metadata(id, on).await?;
            self.jobs
                .enqueue(
                    kinds::METADATA_REFRESH,
                    &serde_json::json!({ "libraryId": id }),
                    Priority::Normal,
                )
                .await?;
        }
        if let Some(on) = patch.tvmaze_metadata
            && on != existing.tvmaze_metadata
        {
            self.repo.set_tvmaze_metadata(id, on).await?;
            self.jobs
                .enqueue(
                    kinds::METADATA_REFRESH,
                    &serde_json::json!({ "libraryId": id }),
                    Priority::Normal,
                )
                .await?;
        }
        self.repo.get(id).await?.ok_or(Error::NotFound)
    }

    pub async fn delete(&self, actor: &Actor, id: LibraryId) -> Result<()> {
        actor.require_admin()?;
        if self.repo.is_dvr(id).await? {
            return Err(Error::Conflict("Use DVR Recordings to delete saved recordings; the recording library is managed automatically".into()));
        }
        if !self.repo.delete(id).await? {
            return Err(Error::NotFound);
        }
        tracing::info!(library_id = %id, "library deleted");
        Ok(())
    }

    /// Admin folder browser for picking library roots (or files with `ext` filter, e.g. `.hef`).
    pub async fn browse(
        &self,
        actor: &Actor,
        path: Option<String>,
        ext: Option<String>,
    ) -> Result<DirListing> {
        actor.require_admin()?;
        blocking(move || paths::list_dirs(path.as_deref(), ext.as_deref())).await
    }

    /// Canonicalize roots and reject duplicates or nesting, within the input and against other
    /// libraries (`except` = the library being updated).
    async fn validate_roots(
        &self,
        raw: Vec<String>,
        except: Option<LibraryId>,
    ) -> Result<Vec<String>> {
        if raw.is_empty() {
            return Err(Error::Validation("a library needs at least one path".into()));
        }
        let roots = blocking(move || {
            raw.iter().map(|p| paths::canonical_root(p)).collect::<Result<Vec<_>>>()
        })
        .await?;
        for (i, a) in roots.iter().enumerate() {
            if roots[i + 1..].iter().any(|b| paths::overlaps(a, b)) {
                return Err(Error::Validation(format!("paths overlap: {a}")));
            }
        }
        for (lib, existing) in self.repo.all_paths().await? {
            if Some(lib) == except {
                continue;
            }
            if let Some(root) = roots.iter().find(|r| paths::overlaps(r, &existing)) {
                return Err(Error::Conflict(format!("{root} overlaps {existing} (library {lib})")));
            }
        }
        Ok(roots)
    }
}

fn scan_payload(id: LibraryId) -> serde_json::Value {
    serde_json::json!({ "libraryId": id })
}

fn library_name(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(Error::Validation("library name must be 1-100 printable characters".into()));
    }
    Ok(name.to_owned())
}
