//! Reading books over the API: an EPUB's documents with a strict content policy, comic pages,
//! the place in the book, "Continue reading", and nothing for people without the library.
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use serde_json::json;

fn write_zip(path: &std::path::Path, entries: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, data) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

async fn add_book(db: &mbl_db::Db, library: i64, title: &str, path: &str) -> i64 {
    let item: i64 = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, title, sort_title, added_at, updated_at)
         VALUES (?, 'book', ?, ?, 100, 100) RETURNING id",
    )
    .bind(library)
    .bind(title)
    .bind(title.to_lowercase())
    .fetch_one(&db.write)
    .await
    .unwrap();
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container) VALUES (?, 'book') RETURNING id",
    )
    .bind(item)
    .fetch_one(&db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, probe, chapters,
                                  part_index)
         VALUES (?, ?, 100, 1, 0, '{}', '[]', 0)",
    )
    .bind(version)
    .bind(path)
    .execute(&db.write)
    .await
    .unwrap();
    item
}

#[tokio::test]
async fn books_are_read_page_by_page_and_remember_the_place() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let root = app.media_dir("Books");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Books", "kind": "book", "paths": [root] })),
        )
        .await;
    assert_eq!(lib.status, StatusCode::CREATED, "{}", lib.body);
    let library = lib.body["id"].as_i64().unwrap();

    let epub_path = std::path::Path::new(&root).join("story.epub");
    let opf = r##"<package><metadata xmlns:dc="x"><dc:title>Story</dc:title></metadata>
<manifest><item id="a" href="text/a.xhtml" media-type="application/xhtml+xml"/>
<item id="b" href="text/b.xhtml" media-type="application/xhtml+xml"/>
<item id="n" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/></manifest>
<spine><itemref idref="a"/><itemref idref="b"/></spine></package>"##;
    let nav =
        r#"<html><body><nav type="toc"><a href="text/b.xhtml">Second</a></nav></body></html>"#;
    write_zip(
        &epub_path,
        &[
            ("META-INF/container.xml", br#"<container><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#),
            ("OPS/book.opf", opf.as_bytes()),
            ("OPS/nav.xhtml", nav.as_bytes()),
            ("OPS/text/a.xhtml", b"<html><body><script>alert(1)</script><p>One</p></body></html>"),
            ("OPS/text/b.xhtml", b"<html><body><p>Two</p></body></html>"),
        ],
    );
    let comic_path = std::path::Path::new(&root).join("comic.cbz");
    write_zip(&comic_path, &[("p2.png", b"second"), ("p1.png", b"first")]);
    let epub = add_book(&db, library, "Story", epub_path.to_str().unwrap()).await;
    let comic = add_book(&db, library, "Comic", comic_path.to_str().unwrap()).await;

    let manifest =
        app.call(Method::GET, &format!("/api/v1/books/{epub}"), Some(&admin), None).await;
    assert_eq!(manifest.status, StatusCode::OK, "{}", manifest.body);
    assert_eq!(manifest.body["format"], "epub");
    assert_eq!(manifest.body["spine"][1]["href"], "OPS/text/b.xhtml");
    assert_eq!(manifest.body["toc"], json!([{ "title": "Second", "index": 1 }]));
    assert_eq!(manifest.body["progress"], serde_json::Value::Null);

    // A document of the book: served, but its scripts can never run.
    let doc = app
        .send(
            Request::get(format!("/api/v1/books/{epub}/resource/OPS/text/a.xhtml"))
                .header(header::AUTHORIZATION, format!("Bearer {admin}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(doc.status, StatusCode::OK);
    let csp = doc.headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(csp.contains("script-src 'none'"), "{csp}");
    // The reader's own colours and text size are inline styles in the page.
    assert!(csp.contains("style-src 'self' 'unsafe-inline'"), "{csp}");
    assert!(
        doc.headers[header::CONTENT_TYPE].to_str().unwrap().starts_with("application/xhtml+xml")
    );
    for bad in ["OPS/../../etc/passwd", "OPS/text/missing.xhtml"] {
        let res = app
            .call(Method::GET, &format!("/api/v1/books/{epub}/resource/{bad}"), Some(&admin), None)
            .await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{bad}");
    }

    // Comic pages in reading order.
    let comic_manifest =
        app.call(Method::GET, &format!("/api/v1/books/{comic}"), Some(&admin), None).await;
    assert_eq!(comic_manifest.body["pages"], 2);
    let first =
        app.call(Method::GET, &format!("/api/v1/books/{comic}/pages/0"), Some(&admin), None).await;
    assert_eq!((first.status, first.body.clone()), (StatusCode::OK, json!("first")));
    let past =
        app.call(Method::GET, &format!("/api/v1/books/{comic}/pages/2"), Some(&admin), None).await;
    assert_eq!(past.status, StatusCode::NOT_FOUND);

    // The place in the book, and "Continue reading".
    let bad = app
        .call(
            Method::PUT,
            &format!("/api/v1/books/{epub}/progress"),
            Some(&admin),
            Some(json!({ "locator": "{}", "progress": 1.5 })),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let saved = app
        .call(
            Method::PUT,
            &format!("/api/v1/books/{epub}/progress"),
            Some(&admin),
            Some(json!({ "locator": "{\"index\":1,\"scroll\":0.5}", "progress": 0.75 })),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["finished"], false);
    let reading = app.call(Method::GET, "/api/v1/books/reading", Some(&admin), None).await;
    assert_eq!(reading.body[0]["item"]["id"], epub, "{}", reading.body);
    assert_eq!(reading.body[0]["progress"], 0.75);
    let again = app.call(Method::GET, &format!("/api/v1/books/{epub}"), Some(&admin), None).await;
    assert_eq!(again.body["progress"]["locator"], "{\"index\":1,\"scroll\":0.5}");
    let done = app
        .call(
            Method::PUT,
            &format!("/api/v1/books/{comic}/progress"),
            Some(&admin),
            Some(json!({ "locator": "{\"index\":1}", "progress": 1.0 })),
        )
        .await;
    assert_eq!(done.body["finished"], true);
    let reading = app.call(Method::GET, "/api/v1/books/reading", Some(&admin), None).await;
    assert_eq!(reading.body.as_array().unwrap().len(), 1, "a finished book is not continued");

    // Someone without the library sees none of it and cannot keep a place in it.
    let other_dir = app.media_dir("Other");
    let other = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Other", "kind": "movie", "paths": [other_dir] })),
        )
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let reader = app.create_user(&admin, "reader").await;
    let me = app.call(Method::GET, "/api/v1/auth/me", Some(&reader), None).await;
    let reader_id = me.body["id"].as_i64().unwrap();
    let restricted = app
        .call(
            Method::PUT,
            &format!("/api/v1/users/{reader_id}/permissions"),
            Some(&admin),
            Some(json!({ "libraryIds": [other] })),
        )
        .await;
    assert!(restricted.status.is_success(), "{}", restricted.body);
    for path in [
        format!("/api/v1/books/{epub}"),
        format!("/api/v1/books/{epub}/resource/OPS/text/b.xhtml"),
        format!("/api/v1/books/{comic}/pages/0"),
        format!("/api/v1/books/{epub}/file"),
    ] {
        let res = app.call(Method::GET, &path, Some(&reader), None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
    }
    let sneaky = app
        .call(
            Method::PUT,
            &format!("/api/v1/books/{epub}/progress"),
            Some(&reader),
            Some(json!({ "locator": "{}", "progress": 0.1 })),
        )
        .await;
    assert_eq!(sneaky.status, StatusCode::NOT_FOUND);
    // A movie id is not a book.
    let not_book = app.call(Method::GET, "/api/v1/books/999999", Some(&admin), None).await;
    assert_eq!(not_book.status, StatusCode::NOT_FOUND);
}
