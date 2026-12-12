# Audiobooks, books and comics

## Audiobook libraries

Add a library of the kind **Audiobooks**. A book can be:

- one `.m4b` file (its chapters show in the player), or
- a folder of parts: `Author/Book title/01 - Opening.mp3`, `02 - ….mp3` and so on.

MBL reads the files' tags: *album* is the book, *album artist* or *artist* the author,
*narrator* (or *composer*) the reader, *series* and *series-part* (or iTunes' *movement*
tags) the series. Without tags the folders are used: the folder of the parts is the book,
the folder above it the author. A `cover.jpg`, `folder.jpg` or a picture with the book's
name next to the files becomes the cover.

On the book's page **Continue listening** starts in the part after the last one you
finished, at the place you stopped. The speed you choose in the player (0.5× to 3×) is kept
for that book in this browser.

## Book and comic libraries

Add a library of the kind **Books & comics**. MBL reads:

| Format | What MBL reads |
|---|---|
| EPUB 2 and 3 | title, authors, series (Calibre's tags or EPUB 3 collections), description, publisher, year, subjects, cover, table of contents |
| CBZ | the pages in natural order (`p2` before `p10`), the first page as cover, `ComicInfo.xml` (series, number, title, writer, year, summary) |
| PDF | the number of pages, title and author |

CBR comics (RAR) cannot be read; convert them to CBZ. Books are not looked up on TMDB.

**Read** opens the reader (`/read/{id}`):

- **EPUB:** one chapter at a time with your text size and a light, sepia or dark page.
  Links between the book's chapters stay in the reader; links out of the book do nothing.
  Scripts in a book never run.
- **Comics:** a page at a time. Click the left third of the page to go back, elsewhere to
  go on; the arrow keys work too.
- **PDF:** the browser's own PDF viewer. MBL's page buttons move it; your place follows
  those buttons only.

Your place is kept on the server, so another browser opens the book where you were. Home
has a **Continue reading** row with books you have started and not finished.

## For developers

- `GET /api/v1/books/{id}`: format, pages or EPUB documents (`spine`), chapters (`toc`)
  and your place.
- `GET /api/v1/books/{id}/pages/{n}` (comic page), `GET /api/v1/books/{id}/resource/{path}`
  (a file inside an EPUB, sent with `Content-Security-Policy: script-src 'none'`),
  `GET /api/v1/books/{id}/file` (the file, with ranges).
- `GET/PUT /api/v1/books/{id}/progress` (`locator` is the reader's own JSON, at most 2000
  characters; `progress` 0–1), `GET /api/v1/books/reading`.
