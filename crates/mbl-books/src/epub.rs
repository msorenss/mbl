//! EPUB 2 and 3: the package document (OPF), its spine and its table of contents.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::xml::{self, Node};
use crate::{BookError, BookInfo, Result, TocEntry, open_archive, read_from, resolve_href};

/// A document in reading order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpineItem {
    /// The entry's name in the archive.
    pub href: String,
    pub media_type: String,
}

/// What a reader needs: documents in order and the chapters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EpubBook {
    pub title: Option<String>,
    pub spine: Vec<SpineItem>,
    pub toc: Vec<TocEntry>,
}

struct ManifestItem {
    href: String,
    media_type: String,
    properties: String,
}

struct Package {
    root: Node,
    base: String,
    manifest: HashMap<String, ManifestItem>,
    spine: Vec<SpineItem>,
}

fn base_of(entry: &str) -> String {
    entry.rsplit_once('/').map(|(dir, _)| dir.to_owned()).unwrap_or_default()
}

fn package(path: &Path) -> Result<(zip::ZipArchive<std::fs::File>, Package)> {
    let mut archive = open_archive(path)?;
    let container = read_from(&mut archive, "META-INF/container.xml", 1024 * 1024)?;
    let container = xml::parse(&String::from_utf8_lossy(&container));
    let opf_path = container
        .descendants("rootfile")
        .into_iter()
        .find_map(|r| r.attr("full-path").map(str::to_owned))
        .ok_or_else(|| BookError::Unreadable("the EPUB names no package document".into()))?;
    let opf = read_from(&mut archive, &opf_path, 8 * 1024 * 1024)?;
    let root = xml::parse(&String::from_utf8_lossy(&opf));
    let base = base_of(&opf_path);
    let mut manifest = HashMap::new();
    for item in root.descendants("item") {
        let (Some(id), Some(href)) = (item.attr("id"), item.attr("href")) else { continue };
        let Some(href) = resolve_href(&base, href) else { continue };
        manifest.insert(
            id.to_owned(),
            ManifestItem {
                href,
                media_type: item.attr("media-type").unwrap_or("").to_owned(),
                properties: item.attr("properties").unwrap_or("").to_owned(),
            },
        );
    }
    let spine = root
        .descendants("itemref")
        .into_iter()
        .filter_map(|r| manifest.get(r.attr("idref")?))
        .map(|m| SpineItem { href: m.href.clone(), media_type: m.media_type.clone() })
        .collect::<Vec<_>>();
    if spine.is_empty() {
        return Err(BookError::Unreadable("the EPUB has no documents to read".into()));
    }
    Ok((archive, Package { root, base, manifest, spine }))
}

fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn non_empty(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

pub(crate) fn inspect(path: &Path) -> Result<BookInfo> {
    let (mut archive, pkg) = package(path)?;
    let meta = pkg.root.first("metadata").cloned().unwrap_or_default();
    let mut info = BookInfo {
        title: meta.first("title").and_then(|t| non_empty(&t.all_text())),
        language: meta.first("language").and_then(|t| non_empty(&t.all_text())),
        description: meta
            .first("description")
            .and_then(|t| non_empty(&strip_tags(&t.all_text())))
            .map(|d| d.chars().take(4000).collect()),
        publisher: meta.first("publisher").and_then(|t| non_empty(&t.all_text())),
        year: meta
            .first("date")
            .and_then(|d| d.all_text().trim().get(..4).and_then(|y| y.parse().ok())),
        pages: u32::try_from(pkg.spine.len()).ok(),
        ..BookInfo::default()
    };
    // Creators whose role (EPUB 2 attribute or EPUB 3 refinement) is not "aut" are left out.
    let roles: HashMap<String, String> = meta
        .descendants("meta")
        .into_iter()
        .filter(|m| m.attr("property") == Some("role"))
        .filter_map(|m| Some((m.attr("refines")?.trim_start_matches('#').to_owned(), m.all_text())))
        .collect();
    for creator in meta.descendants("creator") {
        let role = creator
            .attr("role")
            .map(str::to_owned)
            .or_else(|| creator.attr("id").and_then(|id| roles.get(id).cloned()));
        if role.as_deref().is_some_and(|r| r.trim() != "aut") {
            continue;
        }
        if let Some(name) = non_empty(&creator.all_text())
            && !info.authors.contains(&name)
        {
            info.authors.push(name);
        }
    }
    info.genres =
        meta.descendants("subject").iter().filter_map(|s| non_empty(&s.all_text())).collect();
    for m in meta.descendants("meta") {
        match (m.attr("name"), m.attr("content")) {
            (Some("calibre:series"), Some(series)) => info.series = non_empty(series),
            (Some("calibre:series_index"), Some(n)) => info.number = n.trim().parse().ok(),
            _ => {}
        }
        if m.attr("property") == Some("belongs-to-collection") && info.series.is_none() {
            info.series = non_empty(&m.all_text());
            if let Some(id) = m.attr("id") {
                let position = meta.descendants("meta").into_iter().find(|p| {
                    p.attr("property") == Some("group-position")
                        && p.attr("refines").is_some_and(|r| r.trim_start_matches('#') == id)
                });
                info.number = position.and_then(|p| p.all_text().trim().parse().ok());
            }
        }
    }
    let cover_id = meta
        .descendants("meta")
        .into_iter()
        .find(|m| m.attr("name") == Some("cover"))
        .and_then(|m| m.attr("content").map(str::to_owned));
    info.cover = cover_id
        .and_then(|id| pkg.manifest.get(&id))
        .or_else(|| {
            pkg.manifest
                .values()
                .find(|m| m.properties.split_whitespace().any(|p| p == "cover-image"))
        })
        .filter(|m| m.media_type.starts_with("image/"))
        .map(|m| m.href.clone());
    info.toc = toc(&mut archive, &pkg);
    Ok(info)
}

/// Chapters from the EPUB 3 navigation document or the EPUB 2 NCX.
fn toc(archive: &mut zip::ZipArchive<std::fs::File>, pkg: &Package) -> Vec<TocEntry> {
    let spine_index = |href: &str| -> Option<u32> {
        let href = href.split('#').next()?;
        pkg.spine.iter().position(|s| s.href == href).and_then(|i| u32::try_from(i).ok())
    };
    let mut entries = Vec::new();
    if let Some(nav) =
        pkg.manifest.values().find(|m| m.properties.split_whitespace().any(|p| p == "nav"))
        && let Ok(bytes) = read_from(archive, &nav.href, 4 * 1024 * 1024)
    {
        let doc = xml::parse(&String::from_utf8_lossy(&bytes));
        let base = base_of(&nav.href);
        let navs = doc.descendants("nav");
        let toc_nav = navs
            .iter()
            .find(|n| n.attr("type").is_some_and(|t| t.split_whitespace().any(|x| x == "toc")))
            .or(navs.first());
        if let Some(toc_nav) = toc_nav {
            for a in toc_nav.descendants("a") {
                let (Some(href), Some(title)) = (a.attr("href"), non_empty(&a.all_text())) else {
                    continue;
                };
                if let Some(index) = resolve_href(&base, href).and_then(|h| spine_index(&h)) {
                    entries.push(TocEntry { title, index });
                }
            }
        }
    }
    if entries.is_empty() {
        let ncx_id = pkg.root.first("spine").and_then(|s| s.attr("toc").map(str::to_owned));
        let ncx = ncx_id
            .and_then(|id| pkg.manifest.get(&id))
            .or_else(|| pkg.manifest.values().find(|m| m.media_type == "application/x-dtbncx+xml"));
        if let Some(ncx) = ncx
            && let Ok(bytes) = read_from(archive, &ncx.href, 4 * 1024 * 1024)
        {
            let doc = xml::parse(&String::from_utf8_lossy(&bytes));
            let base = base_of(&ncx.href);
            for point in doc.descendants("navPoint") {
                let title = point.first("navLabel").and_then(|l| non_empty(&l.all_text()));
                let src = point.first("content").and_then(|c| c.attr("src"));
                if let (Some(title), Some(src)) = (title, src)
                    && let Some(index) = resolve_href(&base, src).and_then(|h| spine_index(&h))
                {
                    entries.push(TocEntry { title, index });
                }
            }
        }
    }
    let _ = &pkg.base;
    entries.truncate(2000);
    entries
}

/// The spine and chapters of an EPUB, for the reader.
pub fn epub_book(path: &Path) -> Result<EpubBook> {
    let (mut archive, pkg) = package(path)?;
    let title = pkg
        .root
        .first("metadata")
        .and_then(|m| m.first("title"))
        .and_then(|t| non_empty(&t.all_text()));
    let toc = toc(&mut archive, &pkg);
    Ok(EpubBook { title, spine: pkg.spine.clone(), toc })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::write_zip;
    use crate::{BookFormat, inspect};

    const OPF: &str = r##"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">
    <dc:title>The Fifth Season</dc:title>
    <dc:creator id="a1">N. K. Jemisin</dc:creator>
    <meta refines="#a1" property="role">aut</meta>
    <dc:creator opf:role="ill">Someone Else</dc:creator>
    <dc:language>en</dc:language>
    <dc:date>2015-08-04</dc:date>
    <dc:description>&lt;p&gt;This is the way the world ends.&lt;/p&gt;</dc:description>
    <dc:subject>Fantasy</dc:subject>
    <meta name="calibre:series" content="The Broken Earth"/>
    <meta name="calibre:series_index" content="1.0"/>
    <meta name="cover" content="cov"/>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="c1" href="text/one.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="text/two.xhtml" media-type="application/xhtml+xml"/>
    <item id="cov" href="img/cover.jpg" media-type="image/jpeg"/>
  </manifest>
  <spine><itemref idref="c1"/><itemref idref="c2"/></spine>
</package>"##;

    const NAV: &str = r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>
<nav epub:type="toc"><ol><li><a href="text/one.xhtml">Prologue</a></li><li><a href="text/two.xhtml#x">1. You</a></li></ol></nav></body></html>"##;

    #[test]
    fn epub_metadata_spine_and_chapters() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        let container = br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#;
        write_zip(
            &path,
            &[
                ("mimetype", b"application/epub+zip"),
                ("META-INF/container.xml", container),
                ("OEBPS/content.opf", OPF.as_bytes()),
                ("OEBPS/nav.xhtml", NAV.as_bytes()),
                ("OEBPS/text/one.xhtml", b"<html/>"),
                ("OEBPS/text/two.xhtml", b"<html/>"),
                ("OEBPS/img/cover.jpg", b"jpg"),
            ],
        );
        let info = inspect(&path).unwrap();
        assert_eq!(info.format, Some(BookFormat::Epub));
        assert_eq!(info.title.as_deref(), Some("The Fifth Season"));
        assert_eq!(info.authors, ["N. K. Jemisin"]);
        assert_eq!(info.series.as_deref(), Some("The Broken Earth"));
        assert_eq!(info.number, Some(1.0));
        assert_eq!(info.year, Some(2015));
        assert_eq!(info.description.as_deref(), Some("This is the way the world ends."));
        assert_eq!(info.cover.as_deref(), Some("OEBPS/img/cover.jpg"));
        assert_eq!(info.genres, ["Fantasy"]);
        assert_eq!(info.pages, Some(2));
        assert_eq!(
            info.toc,
            [
                TocEntry { title: "Prologue".into(), index: 0 },
                TocEntry { title: "1. You".into(), index: 1 },
            ]
        );
        let book = epub_book(&path).unwrap();
        assert_eq!(book.spine[1].href, "OEBPS/text/two.xhtml");
    }
}
