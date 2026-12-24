# MBL 3.0

Chosen by the user on 2026-12-24 from the backlog. Branch `feat/3.0`, one commit per part.
Nothing is pushed or released without the user's word.

| # | Part | How | State |
|---|---|---|---|
| 1 | The YouTube program with fewer rights on Windows | When MBL runs as LocalSystem it starts a small step of its own (`mbl-server run-limited`), which starts Python as **LocalService** in a job that ends with it. The program gets to read its own folders and write only its `tmp` and cookies. | |
| 2 | `Content-Security-Policy` for the web app | Header on the page: scripts from MBL, Google's Cast sender and Spotify's player only; no plugins, no foreign frames. Not `frame-ancestors`, as Home Assistant shows MBL in a frame. | |
| 3 | Ambient mode | A tiny copy of the picture, blurred behind the video; the sound may move its strength. Off by default, off with reduced motion for the sound part. | |
| 4 | Karaoke teams | Two to four teams in a room; a team's score is the mean of its singers, so a bigger team does not win by size. | |
| 5 | Karaoke recordings | Recorded in the singer's browser, only after a press; kept per account on the server, to play, download, share with others on the server, or delete. | |
| 6 | Live TV recordings | A size limit for the whole archive; ad breaks found and skipped; more formats; SRT/ASS and teletext/CEA captions to WebVTT. | |
| 7 | Sign-in through LDAP | Bind as the person, over LDAPS or StartTLS; groups for who may sign in and who is admin, as with OpenID Connect. | Built (migration 0061; handbook `ldap.md`) |
| 8 | One design for the Android apps, step D0 | `cargo xtask tokens` also writes `MblTokens.kt`, the icons as SVG and Android's `strings.xml` for 22 languages; checked in CI. | |

Migrations: 0061 and up belong to this branch.
Parts 3–5 touch the players and the karaoke pages, as PR 64 (karaoke in TV mode) does, so they
are built after it is merged, or on top of it.

## Not tried

Filled in as the parts are built.

- Part 7: a real directory (OpenLDAP, lldap, FreeIPA, Authentik, Active Directory); the tests use a
  small one of their own.
