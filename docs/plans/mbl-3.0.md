# MBL 3.0

Chosen by the user on 2026-12-24 from the backlog. Branch `feat/3.0`, one commit per part.
Nothing is pushed or released without the user's word.

| # | Part | How | State |
|---|---|---|---|
| 1 | The YouTube program with fewer rights on Windows | When MBL runs as LocalSystem it starts a small step of its own (`mbl-server run-limited`), which starts Python as **LocalService** in a job that ends with it. The program gets to read its own folders and write only its `tmp` and cookies. | built |
| 2 | `Content-Security-Policy` for the web app | Header on the page: scripts from MBL, Google's Cast sender and Spotify's player only; no plugins, no foreign frames. Not `frame-ancestors`, as Home Assistant shows MBL in a frame. | built |
| 3 | Ambient mode | A tiny copy of the picture, blurred behind the video; the sound may move its strength. Off by default, off with reduced motion for the sound part. | built |
| 4 | Karaoke teams | Two to four teams in a room; a team's score is the mean of its singers, so a bigger team does not win by size. | built (migration 0065) |
| 5 | Karaoke recordings | Recorded in the singer's browser, only after a press; kept per account on the server, to play, download, share with others on the server, or delete. | built (migration 0066) |
| 6 | Live TV recordings | A size limit for the whole archive; ad breaks found and skipped; more formats; SRT/ASS and teletext/CEA captions to WebVTT. | built |
| 7 | Sign-in through LDAP | Bind as the person, over LDAPS or StartTLS; groups for who may sign in and who is admin, as with OpenID Connect. | built (migration 0061; handbook `ldap.md`) |
| 8 | One design for the Android apps, step D0 | `cargo xtask tokens` also writes `MblTokens.kt`, the icons as SVG and vector drawables, and the apps' texts in the web's 22 other languages; checked in CI. MBL-Android copies the files from the tag (agreed 2026-12-24). | built |
| 9 | SearXNG without Docker (added the same day) | One button downloads SearXNG and Python and runs it beside MBL for WebTV's web search ([plan](searxng-one-click.md)). In the Windows service each program is shut out of the other's folder. | built (no migration) |

Three sessions build it, on branches of their own: *MBL Server* (on Windows) takes parts 1, 3,
4 and 5 (migrations 0065–0069; 3–5 touch the same files as PR 64), a session of its own takes
part 7 (0061–0062), and *Mbl server Hallon* (on the Pi) takes 2, 6 and 8 (0063–0064) and puts
the release together.

## Not tried

- Part 1: the installed Windows service (LocalSystem starting the program as LocalService). To do
  before the release if possible; else a fix afterwards. Try it with
  both YouTube and SearXNG on.
- Part 9: Linux; the tests with the real programs have only been run on Windows.
- Part 2: karaoke with a microphone under the new policy; Spotify's player with sound.
- Part 6: a real broadcast. Ad breaks, teletext and closed captions are checked with made-up
  recordings, so how often ads are found on real channels is not known.
- Part 7: a real directory (OpenLDAP, lldap, FreeIPA, Authentik, Active Directory); the tests use a
  small one of their own.
