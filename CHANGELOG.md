# Changelog

All notable changes to this project are documented here. The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Fixed
- **Picture subtitles (Blu-ray and DVD) in films that an NVIDIA or Intel graphics card converts:** the film did not start with them on. The card kept the picture in its own memory, where the subtitles cannot be laid on it, so the conversion stopped at once; with a storage node the server then had to convert the film itself, and "timed out waiting for HLS segment" followed on a Raspberry Pi. Update MBL on the computer that converts.
- **HDR films in 4K that an NVIDIA card converts for a screen without HDR** no longer stop all the time. Where FFmpeg cannot convert the colours with CUDA, as in the one that comes with MBL for Windows, the processor did it in full 4K, slower than the film is watched. The card does it now, and makes the picture 1920 pixels wide first.
- **Picture subtitles in a film with Dolby TrueHD sound** (Atmos on most 4K discs) no longer make the conversion many times slower than the film. FFmpeg repeated the subtitle picture for every small piece of sound, and each one was scaled.
- **Picture subtitles land in the right place** also when they are drawn for another picture size than the film's: in a 4K film they came small in the upper left part, and in a film without its black bars they could fall below the picture.
- **Back to DuckDNS and Let's Encrypt:** the HTTPS page remembers the name and the verification while a Tailscale or local certificate is in use. They were gone after the change, and a new request then tried port 80.

## [3.6.4] - 2027-01-02

### Fixed
- **Films that a storage node converts** no longer stop although the next part has already arrived. On a connection slower than the graphics card, the node told the server what it had sent only after a whole row of parts, and the film waited for that. It tells about once a second now, and does not convert further ahead than the connection can follow. After a jump in the film it stops sending the old place at once. Update MBL on that computer too.
- **Subtitles inside a film on a storage node** are taken out by that computer, and only the text goes over the network. The server read the whole film over the network for them, which could take longer than the film was watched and slowed down the playback meanwhile. A node from before this version, or one without FFmpeg, works as it did.
- **The server's log says** when it starts to take the subtitles out of a film, when they are ready and why there are none.

## [3.6.3] - 2027-01-01

### Added
- **Folders on storage nodes in a library of your choice:** a folder can go into a library you already have instead of getting one of its own, also beside folders on the server and on other computers. **Change library** moves one that is already added; what was watched stays, and a film both had becomes one with two versions.
- **Before you play:** the page of a film or an episode says **Remote library** when the file is on a storage node, and **Remote transcoding** when another computer is ready to convert it. What it says about playback follows the chosen quality now.
- **Automatic quality looks at the connection to a storage node** before the film starts. If it is too slow for the original and that computer can convert video, the film starts at a quality the connection can carry, instead of stopping to buffer first.

### Changed
- **Transcoding on a storage node** is now a switch on the computer's card, in place of the button **Let it convert video**.

### Deprecated
- **`mbl-worker`** goes away in 3.7.0, with **Pair transcode worker** in the web app. A storage node converts video too, without a terminal. Workers that are already paired go on working.

### Fixed
- **Films on a storage node that converts video itself** are read from that computer's own disk. They went over the network to the server and back again first, which made them stop to buffer on a slow connection. Update MBL on that computer too.
- **A removed folder on a storage node** no longer comes back as a library when the node was still reading its files.
- **A film that is slow to start** gets 30 seconds instead of 15 before MBL gives up, for a disk that sleeps or a storage node.
- **The server's log says why** something answered 503, and what another service such as TMDB answered when a job fails.
- **API keys for TMDB and MDBList** are left out of error texts when those services cannot be reached.
- **Tailscale HTTPS:** the help on the HTTPS page shows what is in place and what is left, says that MagicDNS and HTTPS certificates are turned on on Tailscale's website and not in its app, and has the line that installs Tailscale on Linux, with a copy button that works before HTTPS is on.
- **Tailscale in a container** on the same computer is noticed: a second one cannot start beside it, and MBL says so instead of asking for a restart. The line for Linux waits until Tailscale has started.
- **The tray icon on Linux:** the library it talks to the desktop with (`zbus`) is updated to 6.12.0. Before that, another program of someone on the same computer could make it stop answering ([RUSTSEC-2026-0752](https://rustsec.org/advisories/RUSTSEC-2026-0752)). The server does not use it.
- **Handbook:** which TVs need Tailscale, and which do not.
- **Single sign-on handbook:** realm roles from Keycloak need **Add to userinfo**, or MBL never sees them; Pocket ID refuses an `http://` address of MBL unless told otherwise. Signing in is tested with real Keycloak and Pocket ID servers now.

## [3.6.2] - 2026-12-31

### Added
- **Storage nodes without a terminal:** Windows has an installer of its own for the node, which runs it in the background, and Raspberry Pi OS, Debian and Ubuntu need one pasted line. **Add computer** under *Workers & nodes* finds the computer on the network and adds it with one press. Its folders are chosen, added and removed there too. Codes and the commands still work.
- **Let another computer convert video, without a terminal:** a computer added under *Workers & nodes* has **Let it convert video**. The same program shares its folders and puts its graphics card to work for the server. `mbl-worker` is still there for converting only.
- **Subtitle files and music covers from storage nodes:** subtitle files next to a film on a node (`Movie.en.srt`) and covers inside its music files come along.
- **The storage node's card** shows its folders and how many files they have, its free space and version, when it was last seen, and whether the server can reach it now. **Unreachable** means that it reports in but the server cannot open its address, often because of a firewall.
- **Easier to set up a storage node:** `mbl-node pair` finds the computer's address by itself, addresses can be typed without `http://`, and a running node notices added and removed folders within a few seconds. It only needs FFprobe, not all of FFmpeg. Audiobooks can be shared too.
- **Set up Tailscale from MBL:** *Network & remote access* leads through it: install, connect the server with a code for the phone, and the address to open away from home.
- **Email for Gmail, iCloud and Yahoo** takes only the address and an app password. A mail server that says no is explained: what to check, not only its own words.
- **Continue with Tailscale:** the login page has a button for people on the tailnet when **Enable Tailscale identity sign-in** is on. Before, the setting had no button.

### Security
- **Forgot password by email:** the link in the email could lead to an address made up by whoever asked for it. It now leads only to the server's own address or the one chosen under **Server settings → Email**. Servers without email set up, or with `public_url` in the configuration file, were not affected. Until an address is chosen there, links can lead to the server's home-network address: save the email settings once.
- **Sign-in with Tailscale** (off unless turned on) believed the headers that name the user when they came from the same machine. Behind another proxy there, such as Caddy or nginx, someone on the internet could write them and sign in as anyone. MBL asks Tailscale who has the address now. Machines with a tag no longer share one account.

### Fixed
- **Pages outside the sign-in** (sign-in, invitations, a new password, first setup, guests) follow the chosen language in full; many texts there were English.
- **What the server says went wrong** is shown on many pages that had only a general text, such as *Could not save*: passwords, email, Trakt, ratings, subtitles, friends' servers, Funnel and more.
- **Tailscale on Windows:** MBL looked for Tailscale under the wrong name and always said that it was not running, so its address, certificate and Funnel could not be used.
- **Links and QR codes through Tailscale Funnel or Serve** began with `http://`, which does not work there.
- **Turning on Tailscale Funnel** when the tailnet does not allow it says what is missing, instead of showing *On* for an address that does not work.
- **Faster start and seeking when video is converted with an NVIDIA card:** each part of the stream became 10 seconds long instead of 2, so playback started late and could jump when seeking. Intel and AMD cards get the same setting.
- **A transcode worker that is off** was shown as *Idle*. Its card says *Offline* now, and *Transcoding* while it works.
- **A transcode worker without a graphics card** no longer takes over from a server that has one.
- **A game that starts on a transcode worker** stops new jobs within seconds; it could take half a minute.
- **The transcode worker's package for Debian and Raspberry Pi** could not start: it had no account to run as and no place for its settings. The settings, which hold its key, can now only be read by that account and by administrators.
- **Wake-on-LAN** goes out on every network the server is on.
- **Linking another MBL server:** the address can be typed without `http://`, or copied from any page there. When it does not work, MBL says whether nothing answers, the token is not valid, or it lacks a scope. Removing a link also deletes everybody's own tokens for it.
- **A drive that is not connected on a storage node:** all its films were marked missing. They stay now, and the node's card says that the folder is not connected.
- **A folder added to a storage node after another was removed** could end up in the removed folder's library. Folder numbers are never used again now.
- **Removing the last folder on a storage node** did not reach the server.
- **Pairing a storage node again** made a second node with a second copy of its libraries. It keeps its libraries and what was watched now, when both the node and the server are updated.
- **When a storage node is off,** playback says so at once, with the node's name. Before, it failed after several seconds with a message about FFmpeg, and the message and the log held a signed address that opened the file.
- **A file the storage node cannot read** was tried again at every sync, and many of them could keep new files out.
- **A wrong address when pairing a storage node** no longer uses up the code.
- **The storage node's package for Debian and Raspberry Pi** did not start on a computer without MBL's server, because the account it runs as was missing. The node also reads USB drives and home folders now.
- **A storage node only gives out media and subtitles** from its shared folders, whatever else is in them.
- **The storage node's settings file,** which holds its keys, can only be read by the account that made it and by administrators.

## [3.6.1] - 2026-12-30

### Security
- **The tray icon on Linux:** the library it talks to the desktop with (`zbus`) is updated to 6.10.0. Before that, another program on the same bus could cut it off or make it use up to 3 GiB of memory ([RUSTSEC-2026-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740)). The server does not use it.

### Fixed
- **Make karaoke file for videos with another intro, or of another length:** lyrics are written for the record, so for many videos the words came at the wrong time and MBL said that they do not fit. It now looks for the place where they are sung, up to 30 seconds earlier or later, moves the lyrics there, and else tries LRCLIB's lyrics for a recording as long as the video. **Find the timing** works for videos without a karaoke file too, once the voice is separated.
- **A time you set by hand for the words is trusted:** *Make karaoke file* no longer refuses it because few lines start after a pause, as long as the words cover the singing. The timing menu also has small steps around every time you pick.
- **Lyrics timing counts from the karaoke file:** once MBL has made a file, the place where the words were matched is called *On time*, and the menu moves them from there.
- **Play and pause under karaoke:** the shade behind the words no longer covers the video's own controls, which made them look turned off.
- **Notes from a separated voice start on time:** the beginning of a phrase, where the singer slides into the tone, was missing, for every fourth phrase by almost half a second. Songs separated earlier get this with **Improve the backing track**.
- **One button instead of two in the karaoke view:** a song with timed lyrics offers **Make karaoke file**, which makes the backing track too; other songs offer **Make backing track (AI)**, earlier called *Separate the voice (AI)*.
- **Lyrics for videos:** when LRCLIB has the song in several lengths, the one as long as the video goes first.
- **When the words do not fit,** the message says what you can do.
- **Voice separation with HTDemucs on the graphics card in Windows:** it never started there and ran on the processor. It is about twice as fast now on the card it was tried on (RTX 4060). MBL compares one piece with the processor first, and stays on the processor when the card computes something else.
- **The log** in the web app and its export tell how well a karaoke file fitted, and which kind of background job failed and why, without names or folders.

## [3.6.0] - 2026-12-29

### Added
- **Take your files along to another server:** **Account → Files** makes one file of the karaoke files, lyrics, separated voices, subtitles and karaoke recordings on this server, and another MBL server takes it in. It finds the songs and films by their tags and length, not by their file names, and shows what fits before anything is saved. You choose which kinds to take, whether to replace what is already there, and which song it is when several are alike. Administrators take along everything and their own recordings, others their own recordings. The file holds no accounts, passwords or folder names (`/api/v1/files`, `…/export`, `…/import`, `…/transfers`).
- **Quieter vocals in karaoke videos:** **Vocals** under a WebTV or YouTube song, and in TV mode, has **Quieter** and **Off (karaoke)** at once, as for music. Before, the choice only appeared once the server had separated the voice. It works for videos that play through MBL, not while casting.
- **Make karaoke file:** a button in the karaoke view for administrators, for a song with timed lyrics but no karaoke file. It separates the voice first when that is needed, shows how far it has come, and says why when it does not work. `POST …/karaoke/make` for a track or a video (administrators) separates the voice when that is needed and makes the file; `GET` on the same address tells how far it has come and why it could not be made. The lyrics say with `canMakeKaraoke` when it can be offered. It works also when MBL makes no files by itself.
- **A time for each word from LRCLIB:** for many well-known songs LRCLIB knows when each word is sung. MBL now reads that, so the words light up one by one in karaoke, and karaoke files made with AI follow the singing better. Lyrics that MBL already keeps are asked about once more, the next time the song is opened.

### Changed
- **The switch for karaoke files made with AI only decides what is made by itself.** Files that are already made are used also when it is off; **Wrong karaoke file** takes away a single one.
- **Karaoke files made with AI split words by the language they are sung in.** MBL works out the language of each line from its small words, and knows English, Swedish, German, Tagalog, Cebuano and Waray. A last "e" is only silent in English, and in the languages of the Philippines each vowel is sung ("ma-a-a-ri", "ta-o"). Files that are already made are made again the next time the song is opened.

### Fixed
- **Lyrics with a translation in the same lines** give way to the song's own text, when LRCLIB has one for a recording as long. Songs that mix languages are left as they are.
- **Karaoke files made with AI keep every word.** For lyrics with a time for each word, nearly one word in five was left out because no note was heard at its time. Such a word now keeps its time and is shown without a pitch (`freestyle`, an outlined bar). Fewer songs with the right words are refused, and the words of another recording or another song are noticed more often. Files that are already made are made again the next time the song is opened; those an administrator has taken away stay away.
- **Watch together, next title:** the group waits until the players have loaded the next title. Before, it could start while they were still opening it, and everyone missed the first seconds.
- **Watch together in the web player:** someone who joined a group that was already playing could jump again and again without starting, when a jump took a while to load.

## [3.5.0] - 2026-12-28

### Added
- **A recording with only the voice plays over the song** under **Karaoke → Recordings**, in the key it was sung in. `POST /api/v1/karaoke/recordings` takes an optional `key` (−6 to 6 semitones) and every recording tells its `key`; older ones count as 0.
- **The karaoke view on the Chromecast:** cast from the web player's karaoke view, and the TV shows the notes, the words as they are sung and the count-in, not only the text. It needs MBL's own receiver; others keep the text.
- **The time of day in camera recordings:** the player shows what time it was, also in TV mode and when you point at the seek bar. Where Frigate left out a time without motion, the clock jumps and the seek bar has a mark (`parts` in the answers that start a recording or an event). It needs Frigate 0.13 or later.
- **Karaoke files made with AI (experiment):** a switch under **Administration → AI**, off from the start. A song with timed lyrics but no karaoke file then gets one by itself the first time it is opened in karaoke, or when it is put in a karaoke list or a room's queue: MBL separates the voice and puts the words on its notes. Your own files and those from USDB always come first. The notes can be wrong, so they are marked and give no points (`noPoints`). Administrators take a bad one away with **Wrong karaoke file** (`/api/v1/karaoke/made`, `…/karaoke/made` for tracks and videos, `madeWithAi` in the notes, the lyrics and the song book).

### Fixed
- **Downloaded subtitles and subtitles made with Whisper** land on the file that plays. For a film with an optimised copy they were saved with the copy while the original played, so the track could not be chosen. `POST …/subtitles/download` and `…/subtitles/generate` take an optional `partId`, and the progress of a generation tells which file it is for.

## [3.4.0] - 2026-12-27

### Added
- **Search everywhere:** the general search, in the web app and in TV mode, also looks in karaoke and WebTV when you press **Search**. Each place has its own switch, saved on the account (`GET /api/v1/search/sources`, preference `hiddenSearchSources`).
- **WebTV and karaoke videos in a size the Chromecast can show:** when you cast, MBL asks for a video within the receiver's limits, for example 720p for a Nest Hub, without re-encoding. When there is none, it uses the smallest (`profile` in the request and `height` in the answer of `POST /api/v1/online/playback`).
- **Karaoke in another key:** **Key −** and **Key +** in the karaoke view move a song up to six semitones either way at the same speed, and the points follow. In a karaoke room the key counts for everyone, and the panel names singers whose app cannot follow it (`/karaoke/key` for tracks and videos; `key`, `maxKey` and `followsKey` in rooms).
- **Take away a wrong karaoke file from USDB:** administrators press **Wrong karaoke file** in the player. The file goes for everyone and is not fetched for that song again (`DELETE …/karaoke/usdb`, `usdbFile` in the lyrics).
- **TV mode:** **Add to list** on the Karaoke screen puts songs in a karaoke list, also songs found in the karaoke search.
- **Recordings in TV mode:** the Cameras screen has what each camera recorded, hour by hour, for the remote.
- **Live streams with their own sign-in:** cameras whose RTSP streams in Frigate need a user name and a password have a live picture too (**Server settings → Integrations → Cameras (Frigate)**).

### Changed
- **FFmpeg 5.1 is enough**, as in Raspberry Pi OS Bookworm: MBL's tests pass with it, and the message about a missing FFmpeg no longer asks for 6.1.

### Security
- **Stored passwords and keys are encrypted in the database:** HTTPS private keys, and the passwords, keys and tokens of e-mail, DuckDNS, Trakt, Spotify, TMDB, MDBList, OpenSubtitles, USDB, Frigate, MQTT, sign-in providers, friends' servers, nodes, webhooks and plugins. They use the key file `secret.key`, like the authenticator apps since 3.3.0, and old values are encrypted at the first start. Keep a copy of the file somewhere other than your backups. An older version cannot read the new values.
- **Cast of WebTV and karaoke videos:** the Chromecast gets a key that opens that video alone and ends with it, not the account's sign-in (`castToken` in the answer of `POST /api/v1/online/playback`). Addresses in the detailed log no longer include what follows the question mark.
- Password hashes an early version stored for Subsonic apps, and nothing used, are removed.
- **The tray icon on Linux:** another program on the desktop could make it stop answering, through a flaw in a library (RUSTSEC-2026-0724, `zbus` 6.9).

### Fixed
- **Colours that were hard to read:** text in indigo, rose and violet on dark pages, and text on the accent colour in the assistant's chat, the setup steps, the player and the profile picture. A test now measures the contrast.

## [3.3.0] - 2026-12-27

### Security
- **Two-factor secrets are encrypted in the database.** They were stored as plain text, so a copy of the database, such as a backup, was enough to work out someone's codes. The key is in a new file beside the database, `secret.key`. Secrets that are already there are encrypted when the server starts, and nobody has to set up their authenticator again. **Keep a copy of `secret.key` apart from your backups:** a backup restored without it cannot check the codes ([guide](docs/book/src/backups.md#the-key-file)). Backups made before this version still hold the secrets as plain text, and an older version of MBL cannot read the encrypted ones.

### Added
- **Karaoke levels:** each singer chooses **Easy**, **Normal** or **Hard**, which decides how close to the right note counts. Points on Easy are ranked but are no high score (`level` in rooms, results, high scores and history; `hasLevels` tells apps that the server knows levels).
- **Choose the microphone** for karaoke, also one side of a pair on one USB plug. The mic delay is kept for each microphone.
- **Several microphones at one computer:** up to four people sing in a karaoke room from the device that plays the music.
- **`mbl-server disable-2fa <username>`** turns off two-factor sign-in from the server's own terminal, for when the only administrator has lost their authenticator.
- **`mbl-tv` in the Linux packages:** the program that opens TV mode full screen comes with the `mbl` package and the archives, with a unit that starts it at boot on a computer without a desktop (`mbl-tv.service`, off until you turn it on). It needs Chromium, and `cage` when there is no desktop.

### Changed
- **AI assistants can record TV with the permission for it:** the `livetv` scope (**Live TV and recordings**) now has the tools that schedule, repeat, cancel and recover recordings. They needed `admin` before, so the scope did nothing. The same rules apply as in the app: people manage their own recordings.

### Fixed
- **WebTV:** a video with very large frames was said not to be playable on servers with FFmpeg 7, for example a Raspberry Pi.

## [3.2.1] - 2026-12-26

### Changed
- **The cameras are easier to find:** administrators have **Cameras** in the menu before Frigate is connected, with **Connect Frigate** on the page. The settings are called **Cameras (Frigate)** and come first under **Server settings → Integrations**, and the menu follows as soon as they are saved.
- **AI without a graphics card:** vision models that need a graphics card are hidden when the server has none that MBL knows of, for example on a Raspberry Pi. **Show all** brings them back.

### Fixed
- **The graphics card is used from the start:** a new server transcoded on the processor until an administrator had run the hardware self-test. It now tests the hardware by itself a minute after it starts, once, and keeps the result when the hardware can do the work.
- **The hardware self-test on Windows** no longer says "ffmpeg binary not found" for every encoder when FFmpeg is found through the search path.
- **New library:** **Photos** and **Home videos** can be chosen. **Other / Mixed**, which the server refused, is gone.
- **DLNA with Windows:** programs that use Windows' own UPnP client found the server but could not open it.
- **DLNA lists:** a title whose file is missing no longer makes a TV show another title twice or miss one. Libraries with books, which cannot be played over DLNA, are left out.
- **DLNA discovery** follows when the server gets a new address or its network comes up later, and no longer announces addresses that nobody can reach. A TV that keeps its lists reads them again after a library scan.
- **Subtitles from a plugin** can be downloaded in the web app. It asked OpenSubtitles for them instead.
- **A replaced video file:** the picture under **Continue watching** and the subtitles inside the file no longer come from the old version.
- **Library pages:** the next row of posters no longer covers titles and years when the cards are wide. In large libraries **Load more items** is at the end of the list, not above the heading, and the list keeps its place while more is fetched.
- **Hardware & transcoding:** hardware that is not in the computer, such as Intel graphics beside an NVIDIA card, is named once instead of listed as failed, and FFmpeg is asked about it once. A real failure keeps its place, with the whole message under **Show details**.

## [3.2.0] - 2026-12-26

### Added
- **Cameras from Frigate:** see the home's cameras live, what they saw and what they recorded, in the web app and in TV mode. An administrator connects Frigate under **Server settings** and chooses which accounts may look. MBL fetches everything itself, so apps never get Frigate's address or password, and nothing is changed in Frigate (`/api/v1/cameras`; [guide](docs/book/src/cameras.md)).
- **A library remembers how you sort it**, on every device and for each person (`librarySort` in `/api/v1/users/me/preferences`). TV mode can sort libraries too. Dates, years and ratings start with the newest or best.
- **WebTV results show picture, length, channel and date** when the search knows them (`thumbnail`, `durationMs`, `channel`, `publishedAt`). MBL fetches the pictures and makes them small, so apps never connect to the sites. YouTube's own videos are among the results when the YouTube program is on, and what plays at once comes first and needs no check (`canPlay`). **Play** is on every result.
- **WebTV in TV mode:** search with the remote, see pictures, length and channel, start with one press and go on with what you played.
- **Save videos in WebTV** and find them on every device, also in TV mode (`/api/v1/online/saved`). WebTV also remembers your last searches, which only you see and can clear (`/api/v1/online/searches`).
- **Recent channels** in Live TV: the channels you watched last, on every device (`/api/v1/livetv/recent`).
- **Start page:** choose under **Edit menu** what MBL opens on, for example Karaoke or WebTV. It is saved with your account (`startPage`), so your apps can follow it.
- **Edit menu** has its own row at the bottom of the menu, and under **More** on a phone; it was hidden in the user menu. TV mode follows the order you choose, so Karaoke can come first there too.

### Security
- **The log no longer holds what people search for and watch in WebTV.** It had search words, video titles and whole addresses, which for YouTube's streams include your home's public IP address and a signature. Now it names only the site, and `get_logs` for AI assistants cuts addresses in older logs too. Log files are kept for 14 days, so look through older ones before you share them.

### Fixed
- **WebTV checks wait for their turn:** when an app checked several search results at once, all but two were refused with "too many requests".
- **Video files with their index last** play in WebTV. MBL checked only the first megabytes and refused them; now it fetches the index too, without the rest of the file.
- **Continue watching in WebTV shows the video's name** also for videos started by their address, such as karaoke in the apps; it showed the whole address. Older entries get their name too.
- **Sorting a library by date added** works in the web app; it only gave an error. Titles without a year or a rating come last, also with the oldest or lowest first.
- **Switching profile** in the web app also switches menu, language and theme; the last person's stayed until the page was reloaded.
- **The Android apps' texts for the karaoke search** are in `design/android/` in every language; the apps showed them in English.

## [3.1.0] - 2026-12-25

### Added
- **A new karaoke search:** one field on the Karaoke page and in TV mode, and a choice of where to look: **Song book**, **USDB**, **Songs with lyrics** (LRCLIB), **YouTube** or **Everywhere**. Each shows its songs when it answers, and one that is slow or down holds up nothing else. A song found without a video gets videos to choose from, those USDB names first, and its lyrics are looked up by the song's name instead of the video's title. **Add to list** works on every song found, and videos nobody has played yet can now be put in karaoke lists and in a room's queue (`title` and `artist` beside `songKey`). Everyone who may use WebTV can search; only administrators connect the USDB account (`/api/v1/karaoke/search`, `…/sources`, `…/videos`).
- **YouTube is searched directly** by the program that plays its videos, in place of a web search. The yt-dlp plugin in Docker needs version 0.6.0 for it (rebuild the container); an older one still plays videos, and the search then goes through WebTV's search as before.
- **Always use USDB's karaoke file:** a switch at the USDB account under **Server settings → Libraries & metadata**. When someone opens a song or a YouTube video without a karaoke file, in any app, MBL finds it on USDB by artist, title and length and uses it. Your own files always come first, and nothing is written in the music folder (`automatic` in `/api/v1/system/usdb`).
- **Sign out everywhere:** an administrator can sign someone else out on every device under **Users**, for example after a lost phone, without changing their password (`POST /api/v1/users/{id}/sign-out`).
- **Test YouTube:** the YouTube card under **Administration → Plugins** has **Test with a video**, which starts a known video the way WebTV does and says why when it does not work (`POST /api/v1/online/youtube/check`).
- **Find another upload:** when a YouTube video does not start, the player can look for other uploads of the same song or programme; you choose which one to play (`GET /api/v1/online/other-uploads`).
- **Lyrics on the TV when casting:** a song from WebTV with timed lyrics sends them to the Chromecast as subtitles, together with the video's own subtitles.
- **Series data from TVmaze**, for each library under **Libraries → Edit**: fills in what TMDB and your NFO files leave empty for series and episodes, and works without a key. It is off until you turn it on (`tvmazeMetadata` on `/api/v1/libraries/{id}`).
- **Teletext subtitles in recordings on Windows:** the FFmpeg that comes with MBL for Windows can now read them, as on Linux. The installer is about 50 MB larger for it.
- **The Android apps' texts in every language:** `design/android/` now has all 804 texts of the apps in the web app's 22 other languages; 386 were missing, and the apps showed them in English. The apps get them with their next version.
- **The assistant on a Hailo-10H, run by MBL itself:** download a language model on the AI page (Qwen2.5 1.5B, Qwen3 1.7B or Qwen3 4B) and press **Use for the assistant**. It is an experiment: the models are small, answer in English only and often miss things. No Hailo account and no other program is needed. They can search your library, show what you have watched and start a title.
- **A fast model for voice separation in karaoke:** choose between **Fast** (Spleeter, about 30 seconds for a 3-minute song on a Raspberry Pi 5) and **Best quality** (HTDemucs, about 7 minutes) under **AI → Voice separation**. The page shows how long each takes on your computer and how much memory it needs, and **Improve the backing track** in the player makes a single song again with Best quality. ONNX Runtime is now installed together with the model (`GET`/`PUT /api/v1/karaoke/stem-models`, `?model=` when separating).
- **Easier setup of a Hailo board:** the AI page shows the next thing to do with the command to copy, **Install recommended** downloads the models the server lacks, and a list shows which models each HailoRT version gives. The recommended models can now be downloaded for HailoRT 5.1.1, the version Raspberry Pi packages (`POST /api/v1/hw/models/recommended`). Whisper Medium is new in the list.

### Removed
- **Hailo-Ollama:** MBL no longer starts Hailo's model server or downloads its models, as it now runs the same kind of models on the Hailo-10H itself. An assistant that used the one MBL started changes to **This server's NPU** by itself; download the model once under **AI → Engines & models**. A Hailo-Ollama you run yourself still works, as **Other OpenAI-compatible server**. Its old models stay in `/var/lib/mbl/hailo-ollama` until you delete them (handbook *Setting up a Hailo NPU*). The routes under `/api/v1/hw/ollama` are gone.

### Security
- **On Windows, other accounts on the computer can no longer read or change MBL's data.** `C:\ProgramData\MBL` holds the database, keys, backups, logs and recordings, and the installer let every account change all of it. It is now for the service and administrators only, also in existing installations once the installer (or `mbl-server service install`) has run. Opening the folder yourself needs an administrator's approval. A data folder you chose with `--data-dir` keeps the rights it has.

### Fixed
- **Database maintenance removes cache files nothing uses any more**, as the handbook said: artwork no title uses, and subtitles, trickplay pictures and converted downloads of files that are gone. It never did on a server, as it was not told where the cache is.
- **The NPU says why it does not start:** why MBL's bridge to HailoRT could not be built is shown in the NPU log. Before, nothing was.
- **AniList's score can be shown.** The rating settings offered it, but saving it was refused, so it never showed on title pages.
- **AI assistants read the right part of the server's log:** the MCP tool `get_logs` ignored the time it was asked for, took a level as any line with that word in it, and gave the day's oldest lines instead of the newest.
- **Four texts with words in another language:** "Browse" in Japanese was in Korean, also in the Android apps' texts, and one text each in Japanese, Vietnamese and Indonesian had a word in Korean or Russian.
- **Coloured text in the light theme** is readable: labels, badges, links, results and error messages were bright on a nearly white ground, as low as 1.8:1 in contrast. They now reach at least 4.5:1 with every accent colour.

## [3.0.0] - 2026-12-24

### Added
- **Skip ads in recordings.** MBL looks through finished Live TV recordings for ad breaks, and the player shows **Skip ads** in them, or skips them by itself when you choose that in the player's settings. It works on channels that cut to black between adverts, cuts nothing out of the file and can be turned off (handbook *Live TV*).
- **Teletext subtitles and closed captions in recordings** become ordinary subtitles after the recording, so every player can show them. (Teletext needs an FFmpeg with `libzvbi`, as on Linux; the one MBL brings on Windows reads only closed captions.) Channels with formats MPEG-TS cannot hold, such as FLAC sound, are saved as Matroska instead of losing them.
- **A size limit for all recordings** under **Administration → Live TV & DVR → Recordings**: when it is reached, watched and then the oldest recordings are removed, or new ones wait. **Keep** on a recording protects it (`/api/v1/livetv/recordings/settings`, `/api/v1/livetv/recordings/{id}/keep`).
- **One design for the Android apps:** the colours, sizes, icons and translations the web app uses are now written out for them under `design/`, and CI checks that they follow the web.
- **Record your singing:** **Record** in the web's karaoke view records your voice, with the music when it plays on the same device. **Stop and save** puts the recording under **Karaoke → Recordings**, where you can listen to it, download it and delete it. Only you hear it until you turn on **Share**; then the others on the server who can open the song hear it too. Each account has 500 MB unless an administrator changes it there or turns recordings off (`/api/v1/karaoke/recordings`).
- **Karaoke in teams:** the device that hosts a karaoke room can split the singers into two, three or four teams. Everyone chooses a team on their phone, the host can move them, and whoever sings without choosing goes to the smallest team. A team scores the average of its singers, so a larger team does not win by its size. The teams stay from song to song, and the results and the history show them.
- **Ambient light:** the players can fill the black around a video with a soft glow in the colours of the picture, and let it follow the sound. Choose it in the player's settings, under a WebTV or live video, or in the list in TV mode. It is off until you choose it, is remembered per device, and does not follow the sound when the system asks for reduced motion.
- **Karaoke in TV mode:** the web's TV mode has a Karaoke screen for a remote or a game controller, with the song book (search with letters on the screen), your lists, history and top lists. **Open a room** opens a karaoke room with the next song you choose. Videos fill the screen: OK pauses, left and right seek, and up or down lists what else there is, such as the room, its next song, singing for points and the backing track. Songs from the library have the same choices there.
- **Sign-in through LDAP:** people can use their name and password from OpenLDAP, lldap, FreeIPA, Authentik or Active Directory in the ordinary sign-in form, in the web, MBL's apps and Jellyfin and Subsonic apps alike. **Server settings → Users & sign-in → User directory (LDAP)** has the address (LDAPS or StartTLS), allowed and administrator groups, new accounts and a **Test** that says what is wrong. MBL's own accounts work as before, also when the directory is down (`/api/v1/system/ldap`; handbook *Sign-in through LDAP*).
- **SearXNG without Docker:** **Administration → Plugins → Enable SearXNG** downloads SearXNG and Python (54–77 MB, checked against listed checksums) and runs it beside MBL for WebTV's web search, on Linux (64-bit ARM and x86) and Windows. **Update** appears when a signed list has a newer version, and **Remove** deletes everything. An address of your own SearXNG rests while it is on and is used again when you turn it off (`/api/v1/plugin-host/searxng`; handbook *Online discovery*).

### Security
- **The web app only runs MBL's own scripts,** with two exceptions it needs: Google's Cast sender and Spotify's player. A `Content-Security-Policy` makes the browser refuse scripts, plugins and frames from anywhere else, so text from outside, such as a title or a plot, cannot run code in the page.
- **The YouTube programs no longer have the Windows service's rights.** The service may do anything on the computer, and Python, yt-dlp and Deno ran with the same rights. They now run as LocalService without privileges: they can read their own folder and write to a temporary one, and are shut out of MBL's database, backups and settings, and of SearXNG's folder, as SearXNG is of theirs. Only administrators can change the programs. If the rights cannot be limited, YouTube does not start and its card says why.

### Fixed
- **The book reader's own colours, margins and text size** now also apply to books whose pages MBL shuts in.
- **Half-translated texts.** About thirty texts in the web app were partly in English in the other languages, such as "Watch together" in the menu; they are now translated in all of them.
- **The frame round the chosen title in TV mode** was cut off at the left edge of the rows, and a little above and below posters. It is now whole everywhere.
- **Points in a karaoke room** could go on counting against the last song's notes when the next song began while someone sang. They now start over with each song.
- **Notices in the Windows app:** the account page offered to turn them on although the app always refuses them. It now says that they cannot be shown there.

## [2.14.0] - 2026-12-23

### Added
- **YouTube without Docker:** **Administration → Plugins → Enable YouTube** downloads yt-dlp, Python and Deno (about 70 MB, checked against listed checksums) and runs them beside MBL, on Linux (64-bit ARM and x86) and Windows. **Update** appears when a signed list has newer versions, an account's `cookies.txt` can be added for videos that need a sign-in, and **Remove** deletes everything. The container still works and takes over again when you turn this off; it is more shut in and can make the tokens YouTube sometimes asks for (`/api/v1/plugin-host/youtube`; handbook *Plugins*).

### Changed
- **Karaoke has its own place in the menu.** The song book (tracks from the library and videos together), your lists, history, top lists and USDB's lists have moved from a tab in WebTV to a page of their own, which also joins a karaoke room by its code or opens one with the song you choose. On phones it is in the bottom bar, and Live TV has moved to **More**. Old links still work, and the menu can be rearranged as before.

## [2.13.1] - 2026-12-23

### Fixed
- **The statistics page left out WebTV:** videos, songs and series played in WebTV (YouTube too) now count in the plays, time watched, days, people, devices and playback methods, and are listed among the most watched and the latest plays with their site. Administrators see everyone's, as for the library. Counted from this version on; earlier WebTV plays were not kept. In `/api/v1/stats` they are in `topOnline` and `recentOnline`; `topTitles` and `recent` are the library's, as before.
- **The Quest and SteamVR apps have their own names in the statistics:** MBL for Quest, from its version 0.1.14, and MBL VR.
- **Nine MCP tools that answer with a list now work in clients that check the answer**: `list_users`, `list_backups`, `list_installed_plugins`, `list_workers`, `list_remote_nodes`, `list_recordings`, `search_guide`, `get_online_history` and `find_online_series`. The list is now under a name of its own with a `count` (such as `{"users": [...], "count": 2}`), as in the other tools; a client that read the bare list has to follow.
- **YouTube and other WebTV videos stopped starting when an account played two already,** with "No supported playable source was verified". An account can now play four at once (the server still 16), and a fifth says why it does not start, before the site is asked for anything. Over the API the answer to `POST /api/v1/online/playback` is then 503 with that text, not 429.

## [2.13.0] - 2026-12-23

### Added
- **Playlists from Spotify.** Connect your own Spotify account and MBL compares your playlists and liked songs with its own music, shows what it has and lacks, and makes an MBL playlist or a karaoke list of them. The sound always comes from MBL: Spotify's rules allow no lyrics or karaoke over its music. Off until an administrator enters the client ID of the household's own Spotify app (Server settings → Integrations); it needs MBL over https. MBL stores only the sign-in (`/api/v1/users/me/spotify`, `/api/v1/system/spotify`; handbook *Spotify*).
- **A remote for Spotify.** The Spotify page shows what plays on your Spotify account and on which device, with play, pause, previous, next, volume and choice of device (Spotify Connect), and starts one of your playlists there. It needs Spotify Premium; the sound goes from Spotify to the device, never through MBL (`/api/v1/users/me/spotify/player`).
- **Play Spotify in the browser** with Spotify's own player, as one more device for the remote. An administrator turns it on (Server settings → Integrations → Spotify); it is off from the start, since Spotify's program then runs inside MBL's page. It needs Premium and https, pauses when MBL plays something else and ends when you leave the page (`/api/v1/users/me/spotify/player/token`).
- **Karaoke timing found automatically (karaoke step Y7b):** when a video has both a karaoke file and a separated voice, MBL matches the file's notes with the voice and moves the lyrics and notes into place, so files made for another recording fit the video. **Timing** still moves them by hand, and **Find automatically** there asks MBL again. When nothing clearly fits, MBL leaves the timing alone.
- **MBL tells when the YouTube plugin is old:** it runs in its own container, so a new MBL does not update it. **Administration → Plugins** now shows when a newer version exists, with commands to copy that keep the token and cookies.
- **Separate videos ahead of time (karaoke step Y7e, off by default):** when an administrator turns it on under **AI → Engines & models**, videos added to a karaoke list or a room's song queue get their voice separated before their turn, one at a time.
- **A limit for separated videos:** 10 GB unless you change it. When it is full, the videos played longest ago are removed; they can be separated again. Administrators see each video's size and when it was last played, and can **Remove** it.
- **Measure the mic delay:** **Measure** beside **Mic delay** plays a few clicks, listens for them and saves the delay on that device. Nothing is recorded.
- **Karaoke versions (karaoke step Y7d):** **Karaoke versions** under a song's video finds instrumental videos of it. They use the original's lyrics and karaoke file, and MBL compares the music of the two to put the words and notes in the right place, also when the version is played in another key. Comparing needs voice separation for videos turned on; otherwise set **Timing** by hand.
- **Skip parts without music:** scenes and speech in music videos are skipped, once each, with SponsorBlock's marks. Turn it off under the video or in the plugin's settings. Needs yt-dlp plugin 0.5.0.
- **Why a YouTube video does not play (karaoke step Y7c):** MBL says whether the video is private, removed, has an age limit, is not available in your country or needs a sign-in, and what helps. Needs yt-dlp plugin 0.5.0.
- **Cookies for the yt-dlp plugin (optional):** put an account's `cookies.txt` in the plugin's `cookies` folder, and it signs in for the videos YouTube asks that for, and only those. MBL never sees the file.
- **A switch for voice separation in YouTube videos** under Administration → AI → Engines & models (karaoke step Y7a). It could only be turned on in the player, and off only through the API.

### Fixed
- **The server runs on a larger stack on Windows** (8 MB, as on Linux): starting it had come close to Windows' limit of 1 MB, and a debug build crashed at start.
- **Moved subtitles show their new times at once:** when MBL moved a downloaded subtitle to where people speak, it cleared the wrong cache folder, so players could keep the old times. Subtitle search, voice separation, music and books now also use the server's own cache folder and the FFmpeg you have set.
- **Notes from a separated voice came later and later through the song**, 0.4 s after three minutes, so singers were scored at the wrong time. Songs already separated are put right without separating them again.
- **Duets showed only the first singer's words** in the lyrics and the karaoke view; now every singer's lines are there, and lines marked for both singers (`P3` in UltraStar files) belong to both.
- The SearXNG check's lines ran together for screen readers.

## [2.12.1] - 2026-12-22

### Added
- **A video started from USDB's lists offers USDB's karaoke file** under the player (admins): lyrics, notes and points for everyone on the server. Nothing is saved without a press, and a file the video already has is only replaced after a second one.

### Changed
- **The karaoke view over a WebTV video fits the video:** the notes sit at the top and the words at the bottom, sized by the picture instead of the window, on a darker background so they can be read on a white picture. A karaoke room sits beside the video, also in full screen, and **Full screen** is on the picture.

### Fixed
- **"Vocals: Backing track" froze the song and repeated the same moment** in Chrome, for videos and library tracks: the song's own sound was cut off, which stopped its clock. It is silenced instead.
- **Closing a karaoke video went to Web search:** a video chosen in the Karaoke tab now plays there, and closing it returns to the same list, filters and song.
- **Words being sung looked muddy in the karaoke view:** their shadow was drawn on top of them.
- **Many YouTube videos did not start ("No supported playable source was verified"):** YouTube refuses a stream's address for the first seconds after giving it out, and the yt-dlp plugin gave up at once. Version 0.4.0 waits for it, fetches a piece of each stream before offering it, also tries YouTube's embedded player, and starts with the client that worked last. Rebuild the plugin's container to get it. When a site refuses a video anyway, WebTV says so.
- **WebTV stopped a video with "signal timed out"** when saving the position took more than 5 s (a busy server, a slow link): a slow or lost save is now retried with the next heartbeat (15 s each) and only a refusal from the server stops playback.
- **Karaoke over a WebTV video disappeared in full screen** when the video's own full-screen button or a double-click was used: while karaoke is on, the video's button is hidden, a double-click takes the stage (video and lyrics together), and a video that goes full screen alone hands it to the stage.

## [2.12.0] - 2026-12-22

### Added
- **Karaoke history and top lists (karaoke step Y6d).** The Karaoke tab in WebTV has **History**, the songs sung in the karaoke rooms you were in, by room and evening, with who sang and their score, and **Sing** to sing one again. It also has **Top lists** for this week, this month or all time: the best singers by average score, the most sung songs and your own best songs. Guests count under their name (`/api/v1/karaoke/history`, `/api/v1/karaoke/top`).
- **Karaoke lists and a song queue in the karaoke room (karaoke step Y6c).** **My lists** in the Karaoke tab holds lists for an evening, with library tracks and YouTube videos mixed. Add songs with **Add to list** in the song book, sing them, move them and take them off. In a karaoke room, phones signed in to an account see the room's song queue, add songs from the song book (**Add a song**) or a whole list, and can take off their own. The host can move and remove songs and plays the next one with **Play next**. The room follows the song from the music player to WebTV and back (`/api/v1/karaoke/lists`, socket messages `addSong`, `addList`, `removeSong`, `moveSong`).
- **USDB's lists in the Karaoke tab (karaoke step Y6e).** Admins switch between **Song book** and **USDB lists**: USDB's most viewed, best rated or latest songs, in one language or from an edition such as SingStar, 50 at a time, with stars, golden notes and views. Each song shows what MBL has (the track in your library, its karaoke file and where it came from, a video), and offers **Sing**, **Use this file**, **Play video** or **Find video**. A list is read from USDB at most once in three hours, with the admin's own account (`GET /api/v1/karaoke/usdb/chart`).
- **Where content comes from, in the README and the WebTV setup guide.** MBL comes with no videos, lyrics or karaoke files; the yt-dlp plugin is optional and not part of MBL; your own server fetches what you play, and you follow the terms of the sites you use and the copyright law where you live.
- **A Karaoke tab in WebTV: the song book (karaoke step Y6b).** Beside **By series** and **Web search** (`/webtv?tab=karaoke`), so singing is never mistaken for looking for a show. It lists every song that can be sung: library tracks with a karaoke file or lyrics beside them and videos with lyrics, a karaoke file or a separated voice. Each song says where its notes come from (**USDB**, **Uploaded**, **From the folder**, **Notes from the voice**), the game or pack the file names (**SingStar 80s** and the like, from `#EDITION`) and where its lyrics come from (the karaoke file, an LRC file, Karalyr, LRCLIB). Search (the edition included), filter (with notes, from the library, videos), sort (most sung, best score, recently sung) and **Sing**, which opens the player in karaoke or the video in WebTV. MBL looks through the music folders in the background when the book is opened and the last look is more than six hours old; admins can ask again. New endpoints `GET /api/v1/karaoke/book` and `POST /api/v1/karaoke/book/sweep`. WebTV's badges (Y6a) now also say where a video's karaoke file came from.
- **WebTV search says which videos you can sing (karaoke step Y6a):** YouTube results and **Recently watched** get badges for what MBL already has: **Karaoke file**, **USDB has a file** (a USDB page MBL has read links to the video), **Synced lyrics** or **Lyrics**, **Backing track** (voice separated) and **Best score**. Read in one request after the results are shown, from what the server keeps, so searching is no slower and no other site is asked. New endpoint `POST /api/v1/online/songs/lookup` (up to 100 addresses), for the apps too.
- **Plugins can remember and run on a schedule:** small texts between calls (`mbl_storage_get`/`mbl_storage_set`, at most 1 MiB per plugin, deleted with it) and the `task` capability, run every so many hours.
- **Notices to Discord and Telegram** through a new plugin (`plugins/chat-notify`): new titles, libraries that cannot be reached and movie nights, and who watches what only if the administrator turns that on. Plugins with the `notify` capability now get the same events as webhooks; **Send a test message** tries the settings (`POST /api/v1/plugin-host/plugins/{id}/test-message`).
- **WebTV's search box asks plugins:** those that know a site of their own (`online.search`) add what they find, and a plugin can be a whole search engine (`web.search`).
- **DuckDuckGo search can be fixed between releases:** MBL's own DuckDuckGo plugin takes over from the built-in search. A newer version is installed by the daily check; an administrator who removes it keeps it away.
- **Plugins can bring lyrics** (`lyrics` capability): asked for a song, library track or YouTube video, that Karalyr and LRCLIB have no timed lyrics for, when *Lyrics online* is on. A new lyrics plugin is also asked about songs remembered as having none.
- **Karaoke voice controls**: the TV has a volume slider per singer under Voices, and a singer's phone can choose **Hold to sing** instead of **Always on** (the default), sending its voice only while the button is held.

### Changed
- **Plugins say what MBL uses:** the approval dialog and the installed list mark capabilities that MBL does not ask plugins for yet (metadata, images and channels).
- **MBL's plugin repository keeps the five newest versions** of each plugin, so an older MBL still finds one it can run, and is signed: MBL refuses its own repository without a valid signature by MBL's key.

### Removed
- **The YouTube and Spotify demo sources**, which only showed sample titles, with their endpoints `GET /api/v1/plugins/{id}/channels`, `…/channels/{feedId}`, `…/items/{itemId}` and `…/stream/{itemId}`. YouTube plays through the yt-dlp plugin as before.

### Fixed
- **WebTV's search gave up when the first engine failed:** the next one was stopped by MBL's own limit of one request a second. It now waits its turn.
- **The WebTV player's buttons broke words in a narrow window** ("Lyri cs", "Clo se"): the row now wraps whole controls onto a second line.
- **Voices stay on the TV through a queue**: when a karaoke room went on to the next song, a singer's voice fell silent on the TV while the phone still said it was heard. The phone now connects again by itself, and the volumes set on the TV are kept.
- **Watch together keeps people in step**: joining a group no longer stops at "Resume playback?" (the group decides where to start), and a member the group stopped waiting for clears "catching up" once it plays in step again, so the group waits for it on the next stall.

## [2.11.0] - 2026-12-21

### Added
- **YouTube songs get lyrics and karaoke (server, step Y1):** when a YouTube video plays in WebTV, MBL remembers it as a song (`youtube:<video id>`), its artist and title from YouTube's music details or from the video title ("ABBA - Waterloo (Official Music Video)" → ABBA, Waterloo). The playback answer names it in `song`. New endpoints `GET /api/v1/online/songs/{key}`, `…/lyrics` (online lyrics, cached like a track's), `…/karaoke`, `PUT …/lyrics/offset` and `POST …/karaoke/file` (an UltraStar file kept in MBL's data folder). The yt-dlp plugin sends the music details.
- **Karaoke over YouTube videos (step Y2):** the WebTV player offers **Lyrics: Off / Under the video / Karaoke** for a song with lyrics. Karaoke lies over the video, with pitch bars and singing for points when the song has an UltraStar file; **Full screen** takes the video and the lyrics together, and admins get **Timing** as in the music player.
- **Karaoke rooms for YouTube videos (step Y3):** **Open karaoke room** in the WebTV player opens a room for the video like for a track: phones and headsets join with the code or QR, follow or sing, guests included, with the winner screen and the best ten scores per video (`online_karaoke_scores`). Rooms carry `songKey` next to `itemId` (0 for a video); `POST /api/v1/karaoke/rooms` takes `songKey`, the guest routes read the video's lyrics and details, and `GET /api/v1/online/songs/{key}/karaoke/scores` gives its high scores.
- **USDB ↔ YouTube (step Y4):** most USDB songs link to the video their file was made for. For a video playing in WebTV, admins get **Karaoke file from USDB** (needs the server's USDB account): it searches by the song's artist and title, reads the pages of the most viewed results, and puts the files made for this very video first ("Made for this video"). On a track page, **Find its video** on a USDB result shows the videos its page links to, to play in WebTV (`/webtv?play=…`). Pages are read once a month at most (`usdb_song_videos`). Admins can also upload an UltraStar file for a video. New endpoints `GET /api/v1/karaoke/usdb/{id}/videos`, `GET/POST /api/v1/online/songs/{key}/karaoke/usdb`.
- **Voice separation for YouTube videos (step Y5):** off by default; an admin turns it on from the WebTV player (**Turn on and separate the voice**), which lets MBL fetch a video's sound once through the yt-dlp plugin and separate it with HTDemucs like a track. The video then sings for points from its own voice's melody (when it has no karaoke file), and **Vocals: Backing track (AI)** plays the backing in place of the video's sound. Kept under `stems/youtube/<id>/`. New endpoints `GET/POST /api/v1/online/songs/{key}/karaoke/stems`, `GET /api/v1/online/songs/{key}/karaoke/backing`, `GET/PUT /api/v1/karaoke/video-stems`.
- **Setup guide for WebTV search and YouTube** (Administration → Plugins → Online sources): commands to copy for Windows, macOS or Linux that start SearXNG and the yt-dlp plugin in Docker, with a secret and a token MBL makes and fills in. **Test SearXNG** runs a search and says in plain words what is wrong (not running, JSON off, limiter, engines timing out on slow DNS), listing the engines that did not answer. **Add to MBL** adds the plugin by its address alone: MBL reads the manifest from the service (`/v1/manifest`) and checks the token; **Test the plugin** checks it later. The shipped SearXNG files get engine timeouts under MBL's 8 seconds and public DNS. New endpoints `POST /api/v1/online/searxng/check`, `POST /api/v1/plugin-host/plugins/external/connect`, `POST /api/v1/plugin-host/plugins/{id}/check`.
- **YouTube links play from WebTV search and pasted addresses** when an extractor plugin (yt-dlp) handles the site; only "By series" used extractors before.

### Fixed
- **A database moves between Windows and Linux builds:** the Windows installer was built with migrations in CRLF, the Linux and Pi packages in LF, and sqlx checksums the exact bytes, so a database from one would not start with the other (`migration N was previously applied but has been modified`). At startup MBL now takes a stored checksum that differs only in line endings as the same migration and updates it, and `.gitattributes` gives `.sql` files LF on every platform.
- **YouTube through the yt-dlp plugin failed every time:** MBL stopped waiting for a plugin after 10 s, and yt-dlp needs about as long for one video. Extractors now get 40 s; other plugin calls keep 10 s.

## [2.10.1] - 2026-12-20

### Added
- **Upload a karaoke file:** **Upload karaoke file** on a track's page (admins) saves an UltraStar `.txt` from your own computer next to the track, pointed at its audio and checked first; it asks before replacing a file that is there. New endpoint `POST /api/v1/items/{id}/karaoke/file`.
- **Lyrics timing per track:** **Lyrics timing** in the player's settings (admins) moves a track's lyrics and karaoke notes earlier or later for everyone, for files made for another recording. Kept on the server; new endpoint `PUT /api/v1/items/{id}/lyrics/offset`, and lyrics answers carry `offsetMs`.
- **Visualiser in WebTV and Live TV:** the music visualiser (rings, bars, wave) is also offered in the WebTV and Live TV players, over the dimmed picture and above the controls, for streams that come through MBL. The choice is kept apart from the music player's.
- **Open a karaoke room in the Android app**: a scanned room QR code opens the browser, since the app cannot claim every server's own address. On an Android phone the guest page `/sing/<code>` now offers **Open in the MBL app**, which hands the room to the app (or, without it, Chrome opens its store page).

### Fixed
- **Karaoke view:** **Vocals** and **Open karaoke room** under the title could not be clicked, because the player's top bar lay over them (in narrow windows they even sat behind its buttons). The bar now lets clicks through where it has no buttons, and the music view keeps room for it.

## [2.10.0] - 2026-12-20

### Security
- **Plugin engine:** wasmtime 50.0.4 → 50.0.5 for RUSTSEC-2026-0691, -0692 and -0693 (a WebAssembly plugin could crash the server or, with the Winch compiler, corrupt its memory).

### Added
- **Karaoke for any song (voice separation)**: with HTDemucs installed on the AI page (Meta's model, MIT, about 170 MB, with ONNX Runtime), an admin presses **Separate the voice (AI)** in the karaoke view. The server takes the singer apart from the backing in the background: **Vocals: backing track** then plays the song without its singer (much cleaner than the centre cut), and the singer's melody becomes pitch bars and points for songs without an UltraStar file, in the lines of the song's timed lyrics. Done once per song; it runs on the processor (about twice the song's length on an older desktop processor), since DirectML cannot run the model yet.
- **Follow on another device**: from the music player, a QR code lets a phone or headset follow the song (cover, artist and album, progress and lyrics) without sound, or sing along; the room stays open through an album, playlist or book.
- **Cast music and audiobooks**: the TV shows the cover with the artist and album (or author and book), speakers without a screen (Nest Audio, Nest Mini, speaker groups) play music and audiobooks, and an album, playlist or book goes on to the next title on the TV.
- **Karaoke files from USDB**: with an admin's own free USDB account (Server settings → Libraries & metadata, **Test sign-in**), **Karaoke file from USDB** on a track's page searches the UltraStar community's database by artist and title and saves the chosen file next to the track, pointed at the track's audio. Only text files are fetched (at most one request a second); the password is never shown again. New endpoints `GET/PUT /api/v1/system/usdb`, `POST /api/v1/system/usdb/test`, `GET /api/v1/karaoke/usdb/search`, `POST /api/v1/items/{id}/karaoke/usdb`.
- **Ogg music files keep their names**: titles, artists and dates in Ogg Vorbis/Opus files (which keep them on the audio stream, not the container) are read again; such files used to appear under their file name.
- **UltraStar song packs are named properly**: audio files without tags (`Artist - Title/audio.mp3` next to `song.txt`) take their title, artist, year and genre from the UltraStar file; the same song in a second format (`audio.ogg`) uses the same file; and a folder named "Artist - Album" gives the album without the artist.
- **Karaoke room extras**: a colour per singer, a queue (**Sing next**, **Next singer**), a winner screen on every device when a song ends, the best ten scores per song kept as high scores, and guests without an account when the host allows it (a pass for that room only). The QR code now points at `/sing/<code>`.
- **Voices on the TV's speakers**: in a karaoke room, **Sing on the TV** sends the phone's microphone straight to the TV over the home network (WebRTC), where every voice is mixed into the music with a little reverb and a **Voices** volume.
- **Karaoke rooms for several singers**: **Open karaoke room** on the playing device shows a code and a QR code; phones, tablets, laptops and headsets join at `/karaoke/<code>`, follow the lyrics and pitch bars on the room's clock, sing for points with their own microphone and see a live leaderboard (also on the TV). New endpoints under `/api/v1/karaoke/rooms`.
- **Karaoke for points**: with an UltraStar file, **Sing for points** listens to this device's microphone, works out the pitch on the device (nothing is recorded or sent) and scores each note from 0 to 10 000 like UltraStar: the right note in any octave, one semitone either way, golden notes double, a bonus for whole lines. The singer's pitch is drawn over the bars (green when on the note), the score counts up live and a rating shows at the end. Duets let you pick your part; **Mic delay** moves the timing for a device whose points come early or late. The microphone needs HTTPS (or the computer MBL runs on).
- **UltraStar karaoke files**: a `.txt` UltraStar file next to a track (same name, or any `.txt` in the folder whose `#MP3`/`#AUDIO` names the track) gives its lyrics syllable by syllable, and the karaoke view draws pitch bars above the line being sung: higher notes higher, golden notes in gold, freestyle notes as outlines, a playhead, and two lanes for duets. New endpoint `GET /api/v1/items/{id}/karaoke`.
- **Lyrics while music plays, and a karaoke that leads**: lyrics show beside the cover (under it on phones) during ordinary playback, with **Show/Hide lyrics** (key **T**). The line being sung fills from left to right, word by word when the lyrics have word times and over the line otherwise; after an intro or a pause the karaoke view counts the singer in (● ● ●). **Vocals: quieter / off** takes the centre of a stereo mix in the voice band out (works on many studio mixes, not on mono files) — in the settings menu, the karaoke view and the TV list.
- **X-Ray for music and audiobooks**: while a song plays, X-Ray shows the artist (picture, type, country, years, biography) and the album (cover, type, release date, label, genres); for an audiobook, the book with its authors, narrator and series. The cast list stays for films and series.
- **The player's settings in one menu**: on wide screens too, audio track, quality, visualiser, crossfade and sync open from **Settings** above the controls, so the control bar is one row. Music libraries no longer offer "Unwatched only".
- **Artists and albums from MusicBrainz**: artists get their type, country, years, a picture (Wikimedia Commons) and a biography (Wikipedia, with a link to the article); albums get their type, first release date, label, genres and, when the files have none, a cover from the Cover Art Archive. Files tagged with MusicBrainz Picard are matched exactly. Free sources without keys; the files' own covers, genres and years win.
- **Music pages and fewer taps to start music**: a music library shows album covers (or artists) with a play button on each, so one tap plays an album; album pages list the tracks with numbers and lengths, and one tap on a track plays it and the rest of the album; artist pages show the albums by year. The cover is a blurred background on these pages and in the player, which shows it large with the artist and album while a song plays.
- **Album covers, artist pictures and genres for music** from your files: a folder picture or the picture inside the tracks for albums, `artist.*`/`folder.*` in the artist's folder for artists, and genres from the tracks' tags on tracks, albums and artists. Libraries scanned before get them on their next scan.
- **Karaoke view for music.** Synced lyrics light up word by word when the `.lrc` file has word times (enhanced LRC), a click on a line jumps there, and **Karaoke** (button, player settings, **Y**, or TV mode) shows the lyrics full screen with the line before and after.
- **Lyrics online** (off by default): tracks without lyrics of their own get them from Karalyr (word by word) or LRCLIB, looked up by artist, title, album and length and saved per track. Turned on, pointed elsewhere or cleared under *Server settings → Libraries & metadata*; `GET/PUT /api/v1/system/lyrics`, `DELETE /api/v1/system/lyrics/cache`.

## [2.9.0] - 2026-12-16

### Added
- **A music visualiser in the web app** (and so the Windows app and TV mode): rings, bars or a sound wave drawn from the music behind the title, in the accent colour, pulsing with the bass. Turn it on with the button under the title, in the player's settings, with **V**, or in TV mode with Up/Down. Night mode and the visualiser share one audio chain.

## [2.8.0] - 2026-12-16

### Added
- **3D and 180°/360° video for headsets.** MBL reads how a 3D video is packed (side by side or over-under, half or full) and whether it is 180° or 360°, from the file's metadata or from tags in its name such as `.3D.HSBS.`, `.OU.` or `_180_LR`, and tells players in the playback answer (`stereoMode`, `projection`) so MBL Quest can show each eye its half. The title page shows a **3D** or **180°/360°** badge. Files already in the library count too, without being probed again. Converted 3D video keeps each eye in its half; a full picture that must be made smaller anyway is sent as half (a 3840 × 1080 full side-by-side film becomes 1280 × 720 half side by side on a Raspberry Pi, 720 lines per eye instead of 360), and burned-in subtitles are drawn into each eye.

## [2.7.0] - 2026-12-15

### Changed
- **Faster jumps in converted streams.** When the video is re-encoded, the stream is cut in 2-second pieces instead of 6, so after a jump playback starts again sooner: on a Raspberry Pi 5 with a 1080p film about 2 s instead of 4–8 s in the browser, and the Android and Quest apps, which wait for about 5 s of video, no longer need two 6-second pieces. Copied video and Cast are unchanged. The playback answer gains `seekRestartMs`, how long a jump usually takes on this server, for apps that jump to catch up when watching together. The web app (and so the Windows app) uses it too: when a player in a group jumps to catch up to a place that is not loaded yet, it aims that far ahead.

### Added
- **A built-in `quest` playback profile** for MBL Quest (Meta Quest 2 and later), used when the headset sends no profile of its own: H.264 and HEVC (8- and 10-bit, HDR10/HLG) up to 2160p direct-play with AAC, AC-3 and E-AC-3 up to 5.1; AV1, DTS and TrueHD are converted (DTS/TrueHD only the audio).

## [2.6.1] - 2026-12-15

### Changed
- **Code-quality audit, behind the scenes.** No new features: the server's database and service code is grouped by subject, long functions (library scans, starting playback, the MCP tools) are split into small tested pieces, file work in transcoding no longer blocks the server's async threads, and the web player and Live TV page are split into smaller parts. 58 translations left behind by reworded text are removed. The fuzz tests build again and run every night.

### Security
- **Subsonic apps (`/rest/*`) could sign in as anyone.** Token sign-in accepted any 32-character token for a known user name, administrators included, and every Subsonic sign-in saw all libraries regardless of the account's permissions and age limit. Subsonic apps now sign in with the account's password (plain or `enc:`); token sign-in answers "not supported" (code 41), since MBL keeps only a hash of the password. Attempts count against the sign-in limit, the account's libraries and age limit apply, accounts with two-step sign-in are refused, and administrators sign in only at home or over Tailscale. The Subsonic API offers browsing only (no playback); the handbook no longer calls it complete.

### Fixed
- **Odd book files.** An EPUB whose links held a `%` followed by a letter and an accented character made reading it fail, and a PDF full of page-tree markers without their end could keep a library scan busy for minutes. PDF titles written with an odd number of hex digits now read as the PDF standard says.

## [2.6.0] - 2026-12-13

### Added
- **Single sign-on with OpenID Connect.** Sign in with Authentik, Authelia, Keycloak, Pocket ID, Kanidm, Google, Microsoft Entra ID or another OpenID Connect provider (**Administration → Server settings → Users & sign-in**). People link a provider to their account under **Account & security**; optionally an account is linked by the same verified email or made at the first sign-in. Allowed groups limit who may sign in, and administrator groups can decide who is an administrator. Invitations get **Join with …** buttons: the person signs in at the provider and gets an account with the invitation's libraries and age limit, even with new accounts turned off. Passwords keep working. The handbook chapter *Single sign-on* walks through each provider step by step, with a troubleshooting table.

## [2.5.0] - 2026-12-12

### Added
- **Friends on other MBL servers.** Next to each invitation there is now a **Friend link** for someone with their own MBL. They paste it on their server (**Account & security → Servers → Friends' servers**) and from then on open yours with **Open**, signed in, without a password on your server. You see them under **Friends from other servers** on the Users page, with the libraries and age limit of the invitation, and either side can end the friendship.
- **Tailscale Funnel from the Network page.** One switch makes MBL reachable from the internet at the machine's `ts.net` address with a real certificate, without a port forward (also behind CGNAT). MBL adds and removes only its own entry in Tailscale's Serve settings and says what is missing (HTTPS certificates, the `funnel` attribute, `tailscale set --operator=mbl` on Linux). Requests through Funnel always count as internet: no admin pages, no Tailscale sign-in.

### Fixed
- **An empty red box on Sign in a device.** The page drew its error line even when there was no error, and the shared error style made it a red bar. It now appears only with an error.
- **The password form stayed visible under the QR code** after choosing **Sign in with another device** (and under Forgot password). It is now hidden while those are open.

## [2.4.1] - 2026-12-12

### Fixed
- **MBL's players now show up in Home Assistant.** They were announced as MQTT `media_player`s, a type Home Assistant's MQTT integration does not have, so only the two server sensors appeared. Each player is now a device with sensors (state, now playing with series/season/episode, position, duration, progress) and, when the player can take commands, buttons (play, pause, stop, next and previous episode) and numbers (volume, go to position). A playback in an app without a command channel gets only **Stop**. Players are marked unavailable when MBL or the player goes away, and removed after 10 minutes. New commands for automations: `PLAY_PAUSE`, `NEXT`, `PREVIOUS` and `PLAY_ITEM <id> [seconds]` (only titles the player's owner may watch). Playback sessions no longer show up as extra players on the Remote page and in MCP.

### Security
- **A reverse proxy that is not listed in `[server] trusted_proxies`** (for example in Docker or on another machine) made everyone it forwarded look like the proxy's home-network address. Such requests now count as coming from the internet, and the server log names the proxy address to add. A device on the home network that goes through such a proxy counts as away from home until the proxy is listed.

## [2.4.0] - 2026-12-12

### Added
- **Watch together** (like Jellyfin's SyncPlay). **Watch together** on a title page starts a group; others join from the new **Watch together** page (`/together`) and everyone's player follows the group: play, pause, a jump and someone's buffering apply to all, and players that drift are brought back by playing slightly faster or slower, or by jumping. The host can let only themselves control playback. Each member sees only what their libraries and age limit allow; a title someone cannot see is never played for them. REST under `/api/v1/syncplay/…` and a WebSocket per member.
- **Audiobook libraries.** A book is one `.m4b` file or a folder of parts (`Author/Book/01 - ….mp3`); the album, artist, narrator and series tags are read, and the folders fill in what the tags lack. The title page lists the parts, **Continue listening** starts where you left off, and the speed you choose (0.5–3×) is kept per book. Chapters in `.m4b` files show in the player.
- **Book and comic libraries** (EPUB, PDF, CBZ). Title, authors, series, description and the cover are read from the files. A reader (`/read/{id}`) shows EPUB chapters with your text size and a light, sepia or dark page, comics page by page, and PDF in the browser's own viewer; your place is kept on the server, and Home has a **Continue reading** row. Scripts inside books never run. `GET /api/v1/books/{id}` and the routes under it.
- **Music radio, mixes and crossfade** (like Plexamp). After a music library is scanned MBL listens to each track once in the background (tempo, loudness, brightness, beat, key). **Radio** on a track, album or artist plays tracks that sound like it, different each time and without two tracks of one album in a row; Home gets **Mixes**: *Your mix*, *Discovery mix*, *Upbeat mix* and *Calm mix*. The player's settings for music have **Crossfade** (2–12 seconds), which leaves tracks of one album to follow each other as they are. Jellyfin apps' *Instant Mix* plays the same radio. `GET /api/v1/music/radio`, `GET /api/v1/music/mixes`.

### Fixed
- **Automatic quality now steps down when playback keeps stopping.** A file played as it is, or a conversion with one level, could not adapt; after repeated pauses to wait for data the player now asks the server for a lower bit rate (also while casting, when the Chromecast keeps buffering) and says so. 1080p conversions on a graphics card also get a 720p level under them, so the browser can switch by itself.

## [2.3.1] - 2026-12-11

### Fixed
- **QR sign-in pointed at `localhost`** when the page was opened over HTTPS (for example `https://name.duckdns.org:8443`). Browsers use HTTP/2 there, which has no `Host` header, so MBL did not know its own address. It now reads the address from the request, and a link that would still say `localhost` or `127.0.0.1` uses the server's home-network address instead. The same fix applies to password-reset emails, the OAuth details MCP clients read, and MCP clients in a browser over HTTPS (which were refused).
- **Why playback failed is now in the diagnostic log**: the browser's media error and the last HLS error (type, details, segment, HTTP status), so a decoder problem can be told apart from a bad segment.
- **The co-watching chat stops asking the server** once its playback session has ended.
- **The hardware self-test no longer tries Intel Quick Sync (QSV) on a PC without an Intel GPU** (for example an NVIDIA card with the processor's graphics turned off), which only filled the table with failures.

### Security
- **Requests through a reverse proxy could pretend to come from the home network.** Behind a proxy on the same machine, MBL took the client's address from the left end of `X-Forwarded-For`, which the client writes itself, so someone on the internet could reach the admin pages and skip the two-step sign-in admins need away from home. MBL now takes the address the proxy added (the right end). A proxy in a container or on another machine must be listed in the new `[server] trusted_proxies` setting in `mbl.toml` (for example `["172.18.0.0/16"]`); until then everyone it forwards counts as that proxy's address. The MCP server uses the same rule (it also believed `X-Real-IP`).
- **Pairing codes for transcode workers and storage nodes** are now 8 characters (`W-XXXX-XXXX`, letters and digits, any case) instead of 6 digits, the public pair routes allow 5 attempts a minute, and a code can be used once even by two requests at the same moment.
- **The Hailo bridge is built in a folder only MBL can write** (`<temp>/mbl-hailo-<uid>`, mode 0700) instead of a fixed name in `/tmp`, and is loaded only if MBL owns it and nobody else can change it. The packaged service already had a private `/tmp`; this covers other ways of running MBL.
- **The TMDB key is no longer sent back** by `GET`/`PATCH /api/v1/system/settings` (only `tmdbConfigured`), like every other key. Leaving the field empty in Server settings keeps the saved key; **Remove key** clears it.
- **Only admins can make the update check ask GitHub again** (`GET /api/v1/system/update?force=true`); for others `force` is ignored, so nobody can use up GitHub's limit.

## [2.3.0] - 2026-12-10

### Added
- **Apps made for Jellyfin can use MBL** (3.0, first part). With **Server settings → Integrations → Jellyfin apps** turned on, Infuse, Swiftfin, Findroid, Streamyfin and other Jellyfin apps can add MBL as a server, sign in with an MBL account (accounts with two-step sign-in use the app's Quick Connect code, approved under **Sign in a device**), browse films and series, play them (the file as it is when the app can play it, otherwise HLS from MBL), and keep resume points, watched marks and favourites in the MBL account. Library access and age limits are MBL's. Apps on the home network can find MBL by themselves (UDP 7359). Off by default; `GET/PATCH /api/v1/system/settings` has `jellyfinApiEnabled`. Music (artists, albums, lyrics, instant mixes), photos, collections and playlists (made and changed from the app) are included, apps can skip intros and credits MBL has found, and the calls made by Findroid, Streamyfin and Swiftfin (read from their source code) are answered; the apps themselves have not been tried yet. Live TV and Jellyfin's admin screens are not offered. See the handbook chapter *Jellyfin apps*.
- **Statistics.** A **Statistics** page (`/stats`) like Tautulli's: plays and time watched per day, hour and weekday, the most watched titles and most active people, devices, direct play against transcoding with the reasons, home against remote, and the latest plays, for 7–365 days. Admins see everyone or one person; others see their own. Plays now record the device, the position, the length and the time actually played. `GET /api/v1/stats`, MCP `get_statistics`.
- **Theme songs and backdrop videos.** `theme.mp3` (and other audio) or a `theme-music/` folder next to a film or in a series' folder, and videos in a `backdrops/` folder, are found by the scan. The title page can play the theme song quietly and show the backdrop video instead of the picture (each turned on with a button and remembered). Jellyfin apps get them as theme songs and theme videos.
- **Episode orders.** A series can follow absolute numbering, the DVD order or any other episode order TMDB has for it (**Edit metadata → Episode order**); the files keep their numbers and their episodes are matched again. `GET/PUT /api/v1/items/{id}/episode-order`.
- **Anime metadata from AniList.** A library with **Anime metadata from AniList** turned on gets what TMDB lacks from AniList (title, description, genres, poster, banner) and AniList's score; NFO files may name the AniList id.

### Security
- **Email library updated** to lettre 0.11.26 (RUSTSEC-2026-0665, 0666 and 0667: a path traversal in a transport MBL does not use, slow handling of long line endings, and predictable MIME boundaries on WebAssembly).

## [2.2.1] - 2026-12-10

### Added
- **Cast photos from MBL.** Credits have an `id` and `photo`; `GET /api/v1/people/{id}/photo?w=` serves the photo as a resized JPEG, fetched from TMDB once and cached, and only to people who can see a title the person is in. The title page now shows the photos next to the names, and X-Ray uses the same route instead of loading full-size pictures from TMDB.

### Fixed
- **Pictures after signing in with another device.** Signing in to the web app with the QR code or sign-in code (**Sign in with another device**) now sets the session cookie as a password sign-in does; before, that browser showed no posters, backdrops or photos.

### Changed
- **Smaller 720p and 1080p downloads.** Converted downloads aim for a picture quality (CRF 23/22) with a ceiling of 2.5 Mbit/s (720p) or 5 Mbit/s (1080p) instead of a fixed 4 or 8 Mbit/s, and never use more than the original. A test episode went from 1.8 GB to 0.5 GB an hour at the same measured quality (SSIM 0.932 against 0.934), and encoded faster. 4:3 sources stay within 720 lines. Downloads report `estimatedBytes` until ready. Files made the old way are not reused for new downloads.

## [2.2.0] - 2026-12-09

### Added
- **Tray icon and start menu entry (Linux and Windows).** The new `mbl-tray` shows MBL's icon in the notification area or desktop tray: in colour while the server answers, grey when it does not, with the version in its tooltip. A click opens MBL in the browser; its menu has Administration, Server settings and Quit. `mbl-tray --open` only opens MBL.
  - **Windows:** the MSI adds **MBL** (opens MBL) and **MBL tray icon** to the Start Menu, starts the icon at sign-in (feature **Tray icon at sign-in**, on by default) and can start it from the last page. Apps & features shows MBL's icon.
  - **Linux:** the `mbl` package adds **MBL** to the applications menu (Sound & Video) and starts the icon at sign-in through `/etc/xdg/autostart` on desktops with a StatusNotifierItem tray (Raspberry Pi OS, KDE, Xfce, GNOME with the AppIndicator extension).
- **Pictures in the assistant chat.** **Add a picture** (or paste one) sends up to four pictures with a question; they go to the model with that message only and are not saved. `POST /api/v1/assistant/chat` takes `images: [{mediaType, data}]` (JPEG, PNG, WebP or GIF, base64, at most 4 MB each, checked against their content; 422 otherwise) and `GET /api/v1/assistant/status` says whether pictures are accepted (`images`, false when the assistant is an agent program). The Android app uses the same fields.

## [2.1.0] - 2026-12-08

### Added
- **Admin overview.** **Administration → Overview** (`/admin`) shows the server, how long it has run, what is playing, the temperature and the libraries, what needs attention (power or heat problems, a new version, requests waiting, no libraries yet), the latest warnings and errors, and a card for every admin area.
- **More in the player's statistics.** **Stats for nerds** now shows the frame rate actually shown (measured each second), decoded frames and the share dropped, the stream level hls.js plays (resolution, bitrate, frame rate, codecs), the network estimate and the speed of the last segment, the source file (codecs, resolution, HDR, channels, container, overall bitrate, size) and what the server sends (`videoOutput`/`audioOutput` in the playback diagnostics, e.g. `h264 · 1280 px · ≤ 4.0 Mbit/s`, or `copy`).

### Changed
- **Settings in groups.** **Server settings** is split into General, Libraries & metadata, Users & sign-in and Integrations, with a menu on the left (chips on phones); **Account** into Sign-in & security, Email & notices, Ratings & history, Servers and Delete account. The chosen group stays in the address (`?section=`), so it survives a reload and can be linked to. Every setting is still there and cards share one look. In the sidebar, Overview and Server settings come first under Admin.
- **A calmer, more even look.** Page titles share one size, labels, buttons and notices are written in sentence case, and decorative emoji are gone from menus, buttons and headings. On/off settings are switches, tables turn into one card per row on phones, and Workers & nodes, Users and AI agents use the shared cards, status labels, empty states, tables and dialogs (Escape and focus now work in the Create user and Connect an AI agent dialogs).
- **Easier to read.** Text on the accent colour is dark where white was too faint (amber, emerald, rose, cyan, violet; white stays on indigo), and the muted text colour is lighter in the dark and OLED themes and darker in the light theme, so it meets WCAG AA (4.5:1). The search fields on Search and in the TV guide have labels for screen readers. The home row is called "Recently added in …".
- **Admin pages by subject.** What was spread over several pages now has one place each:
  - **AI** (`/admin/ai`): the assistant (was under Server settings), agents and MCP tokens (was AI agents), AI engines, NPU models and Hailo-Ollama (were on Hardware) and server voices.
  - **Network & remote access** (`/admin/network`): remote access, HTTPS, linked servers, DLNA and the Google Cast receiver.
  - **Hardware & transcoding**: this server's encoders, NPU and self-tests, plus workers and storage nodes (was Distributed nodes).
  - **Live TV & DVR** (`/admin/livetv`): tuners, M3U and XMLTV sources, channel settings and virtual channels. The **Live TV** page is for watching: TV guide, Channels and Recordings.
  - **Plugins → Online sources**: the built-in WebDrama and demo sources (were on Live TV) and WebTV's search settings (were on the WebTV page).
  - Radarr, Sonarr, Lidarr and the storage check moved from Requests to **Server settings → Integrations**; the Cast diagnostics to **Diagnostic logs**.
  - Old addresses (`/admin/remote`, `/admin/ai-agents`, `/admin/workers`) lead to the new pages.

### Fixed
- The AI agents link on the server settings page went to a page that does not exist.
- Turning WebDrama off or on cleared its search settings (provider, SearXNG address, Brave key).

## [2.0.0] - 2026-12-08

### Added
- **Trakt: watch history and scrobbling.** Besides ratings, Trakt now syncs what you have watched both ways (a title unwatched on one side is unwatched on the other), takes your place in a title from Trakt, and tells Trakt what you play while you play it (start, pause, stop; 80 % counts as watched). Both can be turned off under **Account → Trakt**.
- **TMDB account.** **Account → TMDB** connects your own TMDB account (approve MBL on themoviedb.org) and keeps your personal ratings of films, shows and episodes the same on both sides. Uses the server's TMDB key.
- **MDBList account.** **Account → MDBList** takes your own MDBList API key and sends your ratings and watch history there, and scrobbles while you play. MBL does not read your MDBList lists back.
- **IMDb ratings for episodes.** An administrator turns on **Server settings → Ratings → IMDb ratings for episodes**: once a week MBL reads IMDb's public datasets and keeps the rating of every episode of a show with an IMDb id. Episode rows show it. IMDb allows the datasets for personal, non-commercial use.
- **Subtitles from sites in WebTV.** Subtitles a plugin finds on an episode's page play in the WebTV player (served by MBL as WebVTT). The yt-dlp extractor (0.3.0) sends the uploader's YouTube subtitles, or YouTube's automatic captions in the video's language. Plugins with the `subtitles` capability are searched next to OpenSubtitles when you look for subtitles for a film or episode.
- **Ratings from plugins.** Plugins with `metadata.ratings` are asked by the hourly ratings job, on the same schedule as MDBList, and their ratings show on title pages. The new **OMDb ratings** plugin gives IMDb, Rotten Tomatoes and Metacritic ratings with a free OMDb key.
- **MBL's plugin repository.** The plugin catalogue lists MBL's own plugins out of the box (`https://msorenss.github.io/mbl/plugins/manifest.json`, built from `plugins/` with the Pages site): official YouTube channels and OMDb ratings install from **Administration → Plugins → Catalogue**. Removing it from the repository list keeps it off.
- **X-Ray, sleep timer and clips in the player.** **X-Ray** shows the cast, the chapter, the line on screen and what MBL sees in the scene. The **sleep timer** stops after 15–90 minutes or at the end of the title, and after three titles in a row start on their own MBL asks **Are you still watching?**. **Clip** makes a link to a stretch of up to ten minutes (`/item/<id>?t=<start>&end=<end>`); the title page then offers **Play clip** and playback pauses at its end.
- **APT repository.** Raspberry Pi OS (64-bit), Debian and Ubuntu install MBL with `sudo apt install mbl` from a signed repository at `https://msorenss.github.io/mbl/apt` and get new versions with `apt upgrade` (setup in the handbook's Linux chapter). It is rebuilt after every release and keeps the three newest. The Raspberry Pi image installs MBL from it.

### Security
- Extism 1.42 on wasmtime 50.0.4; the 14 wasmtime advisories (RUSTSEC-2026-0633 to 0648) no longer need ignoring.

## [1.14.1] - 2026-12-07

### Fixed
- **AI log on servers without a Hailo NPU.** The Hardware page shows an **AI log** under **AI without an NPU** (Windows and PCs) with what Ollama, ONNX Runtime and whisper.cpp saw, said and heard, and why they failed. AI engine events (`mbl::ai`) also join the NPU log, with their model and error.
- **Ollama's reason when a scene description fails.** MBL now logs Ollama's own error (a missing model, too little memory, a model without images, an Ollama too old for the model) with the HTTP status, instead of only "Ollama gave no scene description". It asks with `think: false`, so thinking models no longer spend every word on reasoning and answer empty; an Ollama that does not take `think` is asked again without it.
- **whisper.cpp installs on Windows again.** whisper.cpp's version releases (v1.9.x) carry only the source now; MBL takes the newest numbered build that has `whisper-bin-x64.zip`.
- **Ollama on the same computer is recognised** when its address is the computer's name or LAN address (not only `localhost`), so the Hardware page shows the graphics card's memory and which vision models fit.

### Security
- serde_json 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650).

## [1.14.0] - 2026-12-07

### Added
- **Smart collections and playlists.** Tick **Smart (fills itself from rules)** when making a collection or playlist and choose its rules: libraries, kinds (films, shows, episodes), genres to include or leave out, years, a lowest rating, watched or not, added in the last days, words in the title, the order and how many titles. The list fills itself for each viewer, within their profile's age limit, and changes as the library does. A smart list's rules are edited where it is renamed; titles cannot be added to it by hand. `isSmart` and `smartFilter` (JSON of the new `SmartRules` schema) on the collection and playlist endpoints.
- **Virtual channels from your libraries.** **Create Virtual Channel** now takes libraries and the same rules (without the per-viewer ones), in order or shuffled. Only titles with a file and a known length air, and a show airs its episodes in order. **Refresh** fills a channel again with new titles that match. **Watch Channel** (and ▶ in the guide) starts the title airing now at the channel's place and plays on into the next ones, so the channel moves from title to title like a broadcast. `POST /api/v1/livetv/virtual-channels/{id}/refresh`; the playhead has `currentStartedAt` and `upNext`.
- **Subtitles made with Whisper.** Administrators find **Make subtitles** on a film's or episode's page: Whisper (the Hailo NPU's model, whisper.cpp or another speech engine from **Hardware → AI without an NPU**) listens only where people speak and writes the text as `<film>.<lang>.whisper.srt` next to the video, added as a subtitle track named *Whisper*. Progress shows while it works; it can be stopped, one title at a time, and engines on the graphics card wait for transcoding. `GET`/`POST`/`DELETE /api/v1/items/{id}/subtitles/generate`.
- **Online series on Home.** Shows played in WebTV → By series appear as a row on Home with the last season and episode; a card opens that season in WebTV with the episode marked. `GET /api/v1/online/series/recent`, `DELETE /api/v1/online/series/recent/{tmdbId}`.
- **Region for "Available on".** WebTV's search settings have a region for the streaming services listed for a show (automatic follows the server's age-rating country).

### Changed
- **Long YouTube playlists are read to the end.** The `youtube-official` plugin (0.2.0) follows YouTube's continuation pages (up to 15 more pages), so episodes after the first 100 in a playlist are found.
- **Plugins can send `Referer`, `Origin` and `User-Agent` with a stream.** MBL sends them on every request it relays for that stream (playlists, segments and combined video and audio); other headers are ignored.
- Virtual channels no longer fill missing lengths with 30 minutes, and deleting one also removes it from the guide.
- A downloaded hearing-impaired subtitle keeps the track name *SDH*; the speech map used to retime subtitles is made again when the video file changes.

## [1.13.0] - 2026-12-06

### Added
- **AI without a Hailo NPU (Windows and PCs).** **Hardware → AI without an NPU** shows which engine describes the scene, finds objects and turns speech into text, and sets up the engines that do it where there is no Hailo board: a vision model in **Ollama** for the companion's scene sentences, **YOLO11s through ONNX Runtime** (DirectML on any DirectX 12 graphics card on Windows) for people and objects in the companion and scene search, and **whisper.cpp** for Talk in the chats. ONNX Runtime, YOLO, whisper.cpp and its models install with one click (sizes shown). The NPU is still used first where MBL may use it. While transcoding uses every encoder slot, the engines on the graphics card pause.
- **Vision models for Ollama with a graphics-memory check.** **Hardware → AI without an NPU → Vision models** lists Qwen3-VL, Qwen2.5-VL and Gemma 3 models with their download size and the graphics memory each needs, marks whether it fits the server's card (*Fits*, *Tight*, *Too big*) and recommends the largest that fits. **Install** pulls the model into Ollama with progress; a loaded model shows how much of it really sits on the card.
- **TV mode: tracks and settings with the remote.** While playing, Up or Down (or the remote's subtitle, audio or menu key) opens a list of audio and subtitle tracks to walk with the arrows. A new **Settings** screen in the top bar switches profile (PIN on on-screen digits), sets the subtitle size and turns night mode on or off.
- **Linked servers: continue watching and casting (M5).** Home shows **Continue watching on <server>** for each linked MBL server, read with your own account there (**Account → Linked MBL servers**: make a token on one server, paste it on the other). **Cast** sends such a title to a Chromecast through this browser; the Chromecast plays from the other server, which keeps your place. New MCP tools `start_cast_stream`, `report_cast_progress` and `stop_cast_stream`.
- **The scene question can be edited, and the model knows what it is watching.** **Hardware → AI without an NPU → Scene question** changes what the NPU or Ollama is asked about each frame (with **Restore the default**). The model is told the title, year, genres and a short plot; the characters and their actors can be added too (off by default).
- **NPU log.** **Hardware → AI models for the NPU → NPU log** shows what the NPU's models saw, said and heard, newest first: YOLO's objects, the vision model's scene sentences, Whisper's text, model loads and failures, each with the model, the place in the film and the time it took. It updates every few seconds while open. The server keeps the latest 300 NPU events apart from the general diagnostic log (`GET /api/v1/system/logs?kind=npu`).
- **The companion's personality.** In the player chat, **The companion's personality** lets each viewer tell MBL's own companion how to talk ("talk like a cowboy, in Italian"); the administrator sets a default for everyone else under **Assistant**. It comes after MBL's own rules, so it never spoils and can only read.
- **Your own intervals for companion comments and screenshots.** Next to Low, Medium and High there is **Custom** (any number of seconds from 30), and the screenshot menu has **Custom interval** (from 10 seconds). `PUT /api/v1/companion/sessions/{id}/mode` takes `commentIntervalSecs` and `frameIntervalSecs`; the live context shows `commentIntervalMs` and `frameIntervalMs`.
- **Richer context for the companion.** MBL's own companion is now told the show, season and episode, year, genres, the plot (and not to give away what has not happened yet) and the main cast, and sees the last twelve subtitle lines from the past three minutes (was six lines from 90 seconds).

### Changed
- **Scene sentences without filler.** Openings such as "Based on the provided image," or "The image shows" are removed before the sentence is used and logged, and the default scene question asks the model to start with what is happening.
- **The NPU counters on the Hardware page update live** (every 3 seconds while the page is visible), like the NPU log beside them.

### Fixed
- **HDR on Windows with NVIDIA.** The FFmpeg in the Windows packages has no `tonemap_cuda`, so HDR and Dolby Vision titles were converted with pale colours. NVENC now tone maps them with zscale on the processor (after scaling on the card).
- **Piper on Windows** unpacks with Windows' own `tar.exe` (a Git or MSYS `tar` earlier on `PATH` could not read the zip) and runs without a console window. Browsers read aloud with Microsoft's neural ("Natural") voices first when they have them (Edge on Windows).
- NPU events never reached **Diagnostic logs** (only targets named `mbl_*` were kept, and the NPU logs as `mbl::npu`), and their text (scene sentence, objects, model) was dropped on the way.
- A vision model that does not fit next to the other models on the board (`HAILO_RESOURCE_EXHAUSTED`, e.g. Qwen3-VL 4B next to Frigate's detector) now says so in the log and waits at least 30 minutes before trying again.

## [1.12.0] - 2026-12-06

### Added
- **Notices when MBL is closed (web push).** Under **Account → Notices**, **Turn on for this device** lets movie-night invitations and results reach a phone or computer even when no MBL tab is open. Each browser is listed and can be removed; **Send a test notice** checks it. The time in an invitation is shown in the device's own language and time zone. Notices are encrypted for each browser (RFC 8291) and signed with the server's own key (VAPID, RFC 8292); MBL only sends to the browsers' push services (Google, Mozilla, Apple, Microsoft). Needs HTTPS (or `localhost`); on iPhone and iPad, MBL must be added to the Home Screen first.
- **TV mode.** `/tv` (or **TV mode** in the user menu) is a 10-foot interface for the TV: big type, a clear highlight, and remote-control navigation with the arrows, OK and Back (also Samsung's and LG's Back). It has Home, each library, search with an on-screen letter grid, title pages that start the next episode, and the normal player, where OK pauses and Back closes. `mbl-tv` now opens it full screen in Chromium, Chrome or Edge (`mbl-tv --server …`); on a Pi without a desktop the image's `mbl-tv.service` runs it inside the `cage` kiosk compositor.
- **Qwen3-VL 4B on the Hailo-10H.** **Hardware → AI models for the NPU** lists Hailo's largest scene description model, published for HailoRT 5.5.0 and newer. With an older HailoRT it shows **Needs HailoRT 5.5.0** instead of a download. When installed, MBL uses it before the 2B models. It needs about 6.5 GB of the board's 8 GB.
- **Let's Encrypt through DuckDNS.** Under Server settings → HTTPS → Let's Encrypt, **Verification → DuckDNS (no open port)** proves a `.duckdns.org` name (also `mbl.yourname.duckdns.org`) through DuckDNS's TXT record, so no port has to be forwarded for the certificate or its renewals. The DuckDNS token is stored for renewals and never shown again.

## [1.11.0] - 2026-12-05

### Added
- **Email.** Administrators enter an SMTP server under Server settings → Email (STARTTLS, TLS or none; password never shown again; **Send test**). Everyone can give their account an email address under Account; a new address is confirmed with a six-digit code. Administrators can set someone's address under Users.
- **Forgot password?** on the login page emails a one-time link (valid an hour) to an account with a confirmed address. The answer is the same whether or not the account exists, and one link per account every two minutes at most.
- **Sign-in codes by email.** People without an authenticator app can turn on a code by email after the password (Account → Email, needs the password). An authenticator app, when set up, is used instead.
- **Sign in with a QR code.** **Sign in with another device** on the login page shows a code and a QR code; scanning it with a signed-in phone opens the approval page, and the browser signs in by itself. A signed-out phone signs in first and then lands on the approval page. The authenticator setup shows a QR code too, drawn by MBL itself.
- **Switch servers** under Account → Servers: this server's home-network, Tailscale and public addresses, linked servers and up to 16 servers of your own, each one click away.

### Changed
- Pages that need sign-in send you back to where you were after signing in.
- An administrator turning off someone's 2FA also turns off their sign-in codes by email.

## [1.10.0] - 2026-12-05

### Added
- **Deleting stops Sonarr/Radarr too.** When Radarr or Sonarr has the title you delete, the dialog offers to stop monitoring it there (the film, the show, the season or the episode), so it is not downloaded again. If the service does not answer, nothing is deleted.
- **Extras and editions on the film's page.** Local featurettes, behind-the-scenes clips, deleted scenes, interviews and other extras are listed under **Extras**, grouped by kind, and play in MBL's player. Editions from `{edition-…}` in the file name show in the version picker and under the title.
- **Ordered collections and playlists.** Move items up and down (playlist owners; admins for collections), play a whole list as a queue or add items to the queue. Titles a viewer cannot see keep their place. New `PUT /api/v1/collections/{id}/order` and `PUT /api/v1/playlists/{id}/order`.
- **Downloaded subtitles fit the film.** A subtitle downloaded from OpenSubtitles is matched to where people speak in the video and its file is re-timed when that fits clearly better (a shift or a 25/23.976 fps difference), so it fits everywhere it is played, also on Cast.

### Changed
- **The Hardware page fits the server.** The Hailo NPU sections (NPU card, NPU models, `.hef` pickers, Hailo-Ollama) only show when the server has a Hailo device; elsewhere, such as on Windows, **Show all** brings them back. Device nodes list only the kinds found.
- **Faster re-encoding on the Raspberry Pi.** Software encoding on ARM boards uses x264 `superfast` with CRF 23 instead of `veryfast` with CRF 21: on a Pi 5 with Frigate running it keeps up with real time (1.08× instead of 0.91×) at the same picture quality and about 12 % more bits.

## [1.9.0] - 2026-12-05

### Added
- **Episodes look like episodes.** A season's episode list shows each episode's own picture (from TMDB or a local `<name>-thumb.jpg`; otherwise a picture from the video, then the show's backdrop), its number and title, air date, runtime, TMDB rating, your own rating, progress or a watched mark, and the start of the overview. An episode's page shows its picture instead of an empty poster, the season's or show's poster and backdrop when it has none of its own, and the full air date.
- **Local trailers play in MBL.** A trailer file next to a film (`Heat (1995)-trailer.mkv`, `trailer.mp4` in the film's folder, or a `Trailers` folder) gets a **▶ Trailer** button on the film's page and plays in MBL's own player. Other extras with the same naming (featurettes, deleted scenes, …) are kept with their film, and extras are no longer re-read on every scan.
- **Database maintenance cleans the cache.** Each run removes cache files nothing uses any more: artwork no title uses, and subtitles, trickplay pictures, snapshots and transcoded downloads of media files that are gone. The report shows how many files and how much space; files changed in the last hour are kept.
- **Delete media to free space.** Administrators can delete a film, a show, a season or an episode from disk with **Delete…** on its page, after a preview of the files, folders and space it frees. A title's own folder goes whole when nothing else is in it; files of other titles stay; seasons and shows left empty leave the library. Only files inside the library's folders; not storage-node titles or DVR recordings.
- **Missing episodes in the season list.** When a TMDB key is set, a season's list shows aired episodes the library lacks as grey rows in their place, with title, air date and overview, and a show's season list shows the number missing per season and wholly missing seasons as grey rows. Specials and episodes that have not aired are left out.

### Fixed
- **Release builds show their commit.** `/api/v1/system/info` and the server settings showed `release` instead of the commit the package was built from.
- **Apps can find the server on the local network again (mDNS).** A server on the same network by both cable and Wi-Fi saw its own announcement as a name conflict and renamed itself, so apps got two names that kept changing. MBL now announces itself on one address per network (cable before Wi-Fi) and skips container, VPN and virtual-machine adapters (Docker, Tailscale, Hyper-V/WSL, VirtualBox).
- **Windows firewall.** The installer now also opens TCP 8443 (HTTPS), TCP 8081 (Let's Encrypt verification) and, on the local subnet, UDP 5353 (mDNS) and UDP 1900 (DLNA). It used to open only 8420. Older installs: see *Installing on Windows* for the commands.
- **Let's Encrypt with tplinkdns.com.** When Let's Encrypt cannot look up a name's CAA record because the DNS provider refuses the query (TP-Link's `tplinkdns.com` does), MBL now says so instead of pointing at port forwarding, and suggests a DNS service that answers CAA queries, your own domain, Tailscale or the local CA.
- **Seek previews no longer retry broken files every hour.** The periodic scan re-ran seek previews for the whole library, and files whose previews could not be made were decoded again each time (warnings "trickplay part failed" every hour). A failed file is now skipped until it changes; opening its seek bar still tries once more. The warning names the part and a reason (`timed_out`, `incomplete_frames`, `ffmpeg_failed`, `no_duration`), and the server log has FFmpeg's own message.

## [1.8.0] - 2026-12-03

### Added
- **Trakt sync.** Connect your Trakt account under **Account** (an administrator adds a Trakt app under **Server settings** first) and your own ratings of films, shows and episodes sync both ways every hour; the newer rating wins and removals follow.
- **Your own ratings.** Rate films, shows, seasons and episodes in half stars under the title; sort a library by **My rating**. Ratings are private to each user and profile.

## [1.7.0] - 2026-12-03

### Added
- **Password resets by an administrator.** **Users → Reset password** gives a one-time link (24 hours) to send, or sets a temporary password that must be changed at the next sign-in. **Turn off 2FA** helps someone who lost their authenticator.
- **Account → Password** changes your own password.
- **System media controls.** The player fills in the Media Session API: Windows' media overlay and media keys, Chrome's media hub and Android's notification show the title, episode, show and poster, and can play, pause, seek, stop and skip.
- **MBL Windows app** (WebView2): the web client recognises it and offers no Cast there, since WebView2 cannot cast.

### Changed
- Changing a password needs the current one and signs out the account's other devices; a reset signs it out everywhere.
- Turning off two-factor authentication needs your password or a current code (`POST /api/v1/auth/totp/disable` takes `password` or `code`).

## [1.6.0] - 2026-12-02

### Added
- **Metadata in your language and richer TMDB details.** **Server settings → Metadata language** fetches titles, plots and episode names in that language, with English when nobody translated them. Title pages show a **Trailer** button, status, original language, studios, countries, the collection (TMDB collections become automatic collections) and tags including TMDB keywords. Episodes get guest stars, director and writers; TMDB logos are used when there is no local one. **Edit metadata** can change tags and the trailer.
- **Ratings from IMDb, Rotten Tomatoes, Metacritic, Letterboxd, Trakt and TMDB** on title pages, through a free MDBList API key (**Server settings → Ratings**). MBL fetches them in the background by IMDb/TMDB id, 200 titles per request, within a daily budget, and pauses when MDBList's limit is used up. Admins choose which sources are shown and in which order; each rating links to its page.
- **Local artwork for seasons, episodes and logos.** Season posters (`season01-poster.jpg`, `season-specials-poster.jpg`, `poster.jpg` in the season folder, `season-all-poster.jpg`), episode stills (`<file>-thumb.jpg`) and the title logo, banner and landscape images next to the media are used before TMDB's. The title page shows the logo (`clearlogo.png`) instead of the title text.
- **Full NFO support.** MBL reads `season.nfo` and episode NFOs (also files with several episodes), every rating source in `<ratings>` (IMDb, Rotten Tomatoes, Metacritic, …), tags, every studio, countries, the collection (`<set>`, which becomes a collection in MBL), trailers, poster and fanart addresses and `<lockdata>`. Each library chooses **Local NFO files**: use them first (the default), use only them (no TMDB lookups) or ignore them. An edited `.nfo` is picked up on the next scan. The title API returns `ratings`, `trailerUrl`, `tags`, `studios` and `countries`.
- **WebTV in 720p and 1080p from YouTube.** MBL combines YouTube's separate video and audio streams itself: it fetches them piece by piece through the server and copies picture and sound into HLS segments without re-encoding, so episodes play in HD, can be seeked and resumed, and also play away from home. Needs the yt-dlp extractor 0.2.0 (rebuild its container). Plugins learn that MBL can do this from `separateAudio` and answer with `audioUrl` (plugin ABI 1, optional fields).

### Fixed
- WebTV resume for episodes played through an extractor follows the episode page; it used to follow the stream address, which YouTube signs anew every time, so those episodes always started from the beginning.

## [1.5.0] - 2026-12-01

### Added
- **Plugins.** MBL has its own documented plugin system (ABI 1) with Jellyfin's concepts: WASM plugins run sandboxed in the server (Extism, with time, memory and request limits and network access only to the hosts they declare), and external plugins run as their own service. **Administration → Plugins** installs plugins from a file or from repositories (SHA-256 and optional minisign signatures), asks you to approve what a plugin may do and reach, and has settings, automatic updates, going back a version and adding external plugins. The author guide is the handbook chapter *Plugins*.
- **WebTV → By series.** Pick a show on TMDB and see each episode of a season with the sources MBL found: its own web search and every installed search plugin, in parallel. **Play** verifies the source first and the next episode follows. **Where MBL looked** explains what each provider found. **Available on** lists the streaming services that carry the show in your region.
- **Web search through SearXNG.** The new search setting **Automatic** uses a SearXNG on the server (`packaging/searxng` starts one on `127.0.0.1:8888`) or at an address you enter, and the built-in providers otherwise. Season searches take episode numbers from search results and skip sites that are about shows rather than with them.
- **DuckDuckGo** as a free search provider without a key or extra services; **Automatic** uses it when there is no SearXNG (and no Brave key). DuckDuckGo may answer with a bot check after many searches from one address; SearXNG remains the dependable free choice.
- **Brave Search API** as a search provider without extra services: enter a key under the WebDrama search settings, and **Automatic** uses it when there is no SearXNG. The key is never shown again.
- **YouTube plugins.** *Official YouTube channels* finds full episodes that broadcasters (KBS, MBC, JTBC, ABS-CBN and other verified channels) upload themselves. The external *yt-dlp extractor* (a container you run, with a PO-token provider) makes those links playable in MBL; currently in 360p, and YouTube still refuses some videos.

### Changed
- Online playlists may be up to 2 MiB, so long episodes with signed segment addresses fit. Online sources are fetched over IPv4 first, and a failed connection is retried once.

### Fixed
- Age limits on profiles did not apply to titles matched automatically: the age rating was only set when an administrator typed it in, and a title without a rating is visible to profiles with a PG or higher limit. Films and shows now get their age rating from TMDB or from the `.nfo` file (`<mpaa>`, `<certification>`), and seasons and episodes get their show's. **Server settings → Age-rating country** chooses whose rating is used (US by default, with the US as fallback). Press **Refresh TMDB** on each library once to fill in titles matched earlier.
- Swedish (`Btl`, `11`), German (`FSK …`), British (`12A`, `R18`) and `0` age ratings are understood. `Btl` (all ages) used to count as 12.

## [1.4.5] - 2026-11-29

### Changed
- The documentation is in English throughout and up to date: new handbook chapters for libraries, the AI assistant, speech and voices, linked servers, users and requests, and corrected installation chapters.

### Fixed
- HDR10 HEVC titles converted for a device without HDR (for example the Android app 0.2.3 on a phone without an HDR screen) could fail on a Raspberry Pi with "timed out preparing playback media": decoding and shrinking a 4K 10-bit picture ran slower than real time. The Pi now hands the hardware decoder's frames over as 8-bit and scales them with a cheaper filter; a 4K HDR10 test clip converts at 1.2× real time instead of 0.9×, and its first segment is ready in 6 s instead of 8 s.
- The playback reasons for HDR on a server without tone mapping said "the server has no free transcode capacity" although the title was converted. They now say that HDR is converted without tone mapping and colours can look pale.

## [1.4.4] - 2026-11-27

### Fixed
- Widescreen episodes can now be prepared for 720p offline downloads. The server rounds the scaled dimensions to even values required by the H.264 encoder.

## [1.4.3] - 2026-11-26

### Changed
- The built-in AI companion starts with playback when comments are on, instead of waiting until you write or press Comment now; its first comment comes after about a minute. The title page has an **AI companion** choice next to quality, audio and subtitles: comments often, sometimes or rarely, only answers to you, or off.

### Fixed
- Titles without artwork (a library without TMDB metadata) showed black: the start page's featured title, the Up next cards and the player's Up Next box now show a picture from the video instead.
- An episode without its own artwork shows its show's or season's poster and backdrop (the start page's featured episode was black even when the show had artwork). `ItemSummary` has a new `backdropId`.
- The same show in different folders, or with a release name such as "WEBDL-1080p" in a file name, became two shows; and after TMDB renamed a show, new episodes started a second one. Shows now match on the name with punctuation and case ignored, the name the scanner first saw, and the TMDB id. Duplicates already in the library are merged after the next scan or metadata match: episodes, files and watch state move to the oldest show.
- Episode titles no longer end with quality names like "WEBDL-1080p", "Bluray-2160p" or "HDTV-720p".
- When the NPU fails (for example "vdma channels" when Frigate uses it), MBL waits before trying again (2 minutes for detection; 5, 10, 20 and then 30 minutes for scene descriptions) instead of retrying every frame. The service runs in `/var/lib/mbl`, so HailoRT can write `hailort.log`.
- Watching from outside home on a Raspberry Pi failed with "timed out preparing playback media": the lower WAN bitrate needs a new encode, and without a GPU encoder it is now at most 1280 px wide so the first segment is ready in time.
- "The subtitles could not be loaded" no longer appears when playback itself failed, and goes away after 10 seconds.
- Notices and errors over the player (Cast errors, "Starting playback on the receiver…", next-episode errors) and on the Remote page no longer stay on screen: they clear after 8–12 seconds. The playback error with Retry stays until you act.

## [1.4.2] - 2026-11-23

### Added
- **Companion comments on the remote control**: while you control a player (also one on a linked server) from Remote control, what the companions say about what it plays pops up as a toast on your phone, or is read aloud with "Read companion comments aloud". New `GET /api/v1/players/{id}/comments`, `GET /api/v1/linked-servers/{id}/players/{player}/comments`; MCP `read_companion_chat` takes `player_id` instead of `session_id`.
- **Linked MBL servers**: link another MBL (for example a Windows PC) under Server settings → Other MBL servers, with a token made on it (scopes read and playback). Remote control then shows its players: pause, seek, volume, stop, and play a title from its library there. The user menu opens a linked server's web app. Calls go to the other server's MCP endpoint, so its permissions, network rules and audit log apply; links are for administrators unless shared. New `GET/POST /api/v1/system/linked-servers`, `DELETE /api/v1/system/linked-servers/{id}`, `GET /api/v1/linked-servers`, `GET /api/v1/linked-servers/names`, `GET /api/v1/linked-servers/{id}/search`, `POST /api/v1/linked-servers/{id}/players/{player}/command`, `POST /api/v1/linked-servers/{id}/players/{player}/play`.
- Comments on the TV keep coming when the phone sleeps: MBL's Cast receiver fetches the session's comments from MBL itself with a token for that session only, and reads them aloud with the server's voice when reading aloud is on. This needs MBL's HTTPS address (on a plain LAN address the phone still relays the comments). New `POST /api/v1/companion/sessions/{id}/receiver-token`, `GET /api/v1/companion/receiver/{id}/reactions`, `GET /api/v1/companion/receiver/{id}/speech/{reaction}`.

### Fixed
- Phones turned sideways got the tablet layout sized for a tall screen (the start page's banner and a title's backdrop filled the whole height); short landscape screens now size these by height.
- Casting with MBL's own receiver to a Chromecast that reports 1080p failed on a Raspberry Pi with "timed out preparing playback media": without a GPU encoder, Cast is now encoded at most in 720p.
- A long Cast session stopped after about 25 minutes ("evicting HLS session to enforce transcode disk quota"): already played segments of Cast streams are now removed (a minute behind is kept), and a stream someone is watching is never stopped to make room.

## [1.4.1] - 2026-11-22

### Fixed
- On phones the player's audio, quality, sync and subtitle settings are in one sheet behind **Settings** instead of crowding the controls.
- The player's chat button always opens the chat (it did nothing while Cast was starting); the assistant chat on phones no longer hides its input under the bottom tabs.
- "Starting playback on the receiver…" goes away once the TV plays, and "Preparing subtitles…" is no longer shown while casting.
- `url` 2.5.9 (RUSTSEC-2026-0592: stack overflow on nested `blob:` URLs).
- The Windows packages now include FFmpeg's license (GPL-3.0) and where to get its source, as the GPL requires.
- Only voices free for any use are offered for reading aloud (public domain, CC0 or CC BY with the credit shown); Hindi, Chinese, Italian and Arabic have none yet.

### Added
- While casting, the player chat can show companion comments **on the TV**, over the video, instead of on the phone (Show comments: On this device / On the TV). Needs MBL's own Cast receiver; with Google's standard receiver the choice explains why it is off.
- **Language models on the Hailo-10H (Hailo-Ollama)** for the assistant without a cloud service: start Hailo-Ollama, download and remove its models under Hardware → Language models on the NPU, then pick the Hailo-Ollama provider in the assistant settings. MBL runs it on `127.0.0.1:8000`, shares the board with Frigate, starts it again after a restart and stops it with the NPU switch; one you run yourself is used as it is. The Hailo guide explains installing it, also next to a HailoRT from Hailo's Developer Zone. New `GET /api/v1/hw/ollama`, `POST …/start`, `POST …/stop`, `POST /api/v1/hw/ollama/models/{name}/pull`, `DELETE /api/v1/hw/ollama/models/{name}`.
- **Reading aloud on the server with Piper**, for browsers without voices of their own (Chromium on a Raspberry Pi has none). Install the program (about 25 MB) and a voice per language (about 60 MB; 17 languages) under Hardware → Voices for reading aloud. Replies use the browser's own voice for the language when it has one, otherwise the server's. New `POST /api/v1/speech/say`, `GET /api/v1/speech/voices`, `POST /api/v1/speech/piper`, `POST/DELETE /api/v1/speech/voices/{language}`; `serverVoices` in the speech status.
- The diagnostic log shows what the NPU models do: what Qwen says about the scene and how long it took, which objects YOLO saw, what Whisper heard, and when the scene model loads.
- **Match subtitles to the speech** (an option): MBL finds where people speak in the audio and moves the subtitles there, also when they were timed for another frame rate, and leaves them alone when they already fit. The speech is mapped in the same read of the file as the subtitles.
- Subtitle settings (size, font, colour, background and matching) sit next to quality and audio before playback and in the player's settings; the subtitle menu keeps the languages.

### Changed
- Every MBL installation now casts with MBL's own Cast receiver (application ID `4D0903C0`), so all get the receiver's capability check and comments on the TV. Browsers that had saved the earlier ID `422EE6A6` move to the new one; the standard receiver can still be chosen under Settings.
- **Read replies aloud** picks a voice for your language and says so when the browser has no voices at all (Chromium on Linux, including on a Raspberry Pi, has none without a speech engine), instead of staying silent.
- **Talk** stops by itself after a moment of quiet (or after 8 seconds without speech), so one click is enough; holding the button or clicking again still works. A tap that records nothing gives "No speech was heard" instead of an error, and the server logs why a recording could not be read.

## [1.4.0] - 2026-11-22

### Added
- Edit the menu: choose **Edit menu** in the user menu to hide entries and change their order within each group (drag an entry, or use the arrows). The layout is saved with your account, so every device shows the same menu; **Reset to default** brings back the standard menu. Home is always shown.
- **Open in Radarr/Sonarr/Lidarr** for administrators: on requests and on movie and show pages. It opens the title in the download service when the service has it, otherwise the service's start page, and appears only for services with an address and an API key. New `GET /api/v1/requests/arr-links`, `GET /api/v1/requests/{id}/arr-link` and `GET /api/v1/items/{id}/arr-link`.
- Guests at movie night: the host chooses **Invite guests** and shares a link; anyone can join with just a name, without an account, and swipe with the others. A guest's votes are bound to their browser, not to the name they type. Guests see only what the host's profile may see. **Turn off guest link** removes the guests and their votes.
- Plan a movie night: choose a time and who to invite. Invited people are members right away and get a notice in MBL (and a system notification when the browser allows it). Voting closes at that time and the most liked title wins; everyone gets the result. New webhook events `movienight.scheduled` and `movienight.decided`.
- Screenshots to the AI: in the player chat, choose how often a picture of the scene may go to the AI (off by default). The built-in companion sees the scene with your question, and the assistant chat can look at your screen when you ask what is on it; it is never a picture from later than where you are. Images reach the model as images for Claude and OpenAI-compatible providers. New MCP tool `get_companion_frame` (82 tools) and `GET /api/v1/companion/sessions/{id}/frame`.
- Find subtitles: with an OpenSubtitles API key under Server settings (an account allows more downloads per day), **Find subtitles** on movie and episode pages and in the player's subtitle menu searches by language and downloads the subtitle next to the video as `<name>.<language>.srt`. It becomes a track at once, and in the player it is selected right away.
- What's missing: a show page lists the aired episodes you lack compared with TMDB (gaps, later episodes and whole seasons, with titles; not specials or unaired episodes), and a TV or movie library page lists shows with missing episodes and released movies from collections you have part of. Each can be requested, which goes on to Sonarr/Radarr when connected. New `GET /api/v1/items/{id}/missing` and `GET /api/v1/libraries/{id}/missing`.
- Database maintenance under Server settings: at a chosen hour the server optimizes the database, vacuums when much of it is unused, keeps a number of automatic backups and removes old finished jobs. Titles whose files have been gone for a chosen number of days can be removed automatically or after a preview, together with empty seasons and shows; libraries whose folders cannot be read are left alone. New MCP tool `run_maintenance` (83 tools).
- Talk to the chats: **Talk** in the player chat and the assistant chat turns speech into text, on the server with Whisper on a Hailo-10H when a model is installed, otherwise with the browser's recognition. **Read replies aloud** speaks the answers, with the film turned down meanwhile. New `GET /api/v1/speech/status` and `POST /api/v1/speech/transcribe`.
- The companion knows what is on screen without a picture leaving the server: the live context has a scene analysis of the frame at your position, with objects detected by a Hailo NPU (and a sentence when a vision-language model is installed), kept apart from rough colour guesses. Verified on a Hailo-10H with YOLOv11s next to Frigate; not on a Hailo-8.
- With a vision-language model on a Hailo-10H (`Qwen2-VL-2B-Instruct.hef` in `/var/lib/mbl/models`) the scene analysis includes a sentence or two about who is in the picture and what is happening. The model now stays loaded between frames (6–11 s per frame instead of about 100 s).
- **AI models for the NPU** on the Hardware page: shows the NPU, the HailoRT version and the models MBL uses (Qwen2-VL for scene descriptions, Whisper for speech), downloads the build matching the installed HailoRT from Hailo's server with progress, checks it and shows which model is in use. New guide [Setting up a Hailo NPU](docs/book/src/hailo-setup.md).
- Raspberry Pi: transcoding segments now go to memory (`/run/mbl/transcode`) instead of the SD card when the machine has at least 4 GB of RAM. The rule existed but was never applied, so every transcode wrote several MB/s to the card. The packaged service unit gets `RuntimeDirectory=mbl`.
- Settings are kept in memory and database connections stay open, so a busy SD card (for example one Frigate records to) no longer holds requests up for seconds on a settings read or a reopened connection.
- **Continue watching** shows the picture where you stopped instead of the poster: `GET /api/v1/items/{id}/snapshot?at=` takes one frame (480 px, rounded to 10 seconds, cached on disk, two at a time), and the card falls back to the poster when there is none.
- Subtitles inside a file no longer take minutes each: the first request takes out every text track in one read of the file (Dark Matter: 44 tracks in 68 s, then 0.01 s each, where one track took 132 s before), a background job prepares them after a scan, and the player says "Preparing subtitles…" instead of showing nothing while it waits.
- Speech recognition no longer returns text Whisper invents over music or silence (fragments like "nd", stray numbers, a row of accents at the end).
- **Let MBL use the NPU** switch and live activity on the Hardware page: what MBL has loaded, how many frames, scene descriptions and transcriptions it did since start, and the last problem. MBL now connects to the board only when a model is needed, shares one connection per model across the server and lets go after 2 minutes (detection) or 15 minutes (scene description) without use. The scene description model loads when a companion joins, not mid-conversation, since loading it slows Frigate for about 40 seconds, so Frigate and other programs get the board's connections back. Before, every part of MBL that could use the NPU opened its own connection at startup and kept it.

### Changed
- **Play** and **Cast to TV** work on a show or season page: they start the episode after the last one you finished (continuing where you stopped if you started it), a started episode if you have not finished any, or the first episode. The button shows which one, for example "Resume S2E9", and playback continues with the next episode. New `GET /api/v1/items/{id}/next-episode`.

### Fixed
- Sound out of sync after resuming in the middle of a file (not from the start). When the video is copied it can only start at the keyframe before the saved position, while the sound started exactly at the position; players that line up the first frames then ran the sound ahead by up to a few seconds. The sound now starts at the same keyframe.
- The MCP tool `create_backup` saved backups in a folder relative to the server's working directory, which the installed service may not write to; backups now go next to the database in `backups/`.
- The chat button in the player was invisible on computers without an emoji font (common on Linux, including Raspberry Pi OS): it was a 💬 emoji. It now has its own icon and the label **Chat**, and so does the assistant button in the top bar. The subtitle button no longer shows an emoji either.

## [1.3.10] - 2026-11-20

### Added
- Built-in AI assistant. An administrator chooses a language model under **Server settings → AI assistant**: Claude (Anthropic), OpenAI, Google Gemini, OpenRouter, Groq, Mistral, DeepSeek, any OpenAI-compatible server, or a local Ollama, LM Studio or Hailo-Ollama. The settings fetch the provider's models and test the connection, including whether the model can use tools. The API key is never shown again after saving. The assistant uses MBL's own tools as the person asking, so library access, age limits and spoiler protection apply. What it may do is set per role: for administrators and for other users, from reading only up to everything an admin can do (other users can never give it admin, user or remote access, and it never gets more than the person's own rights). It asks in the chat before it changes anything. With playback allowed, "play …" starts the title in your browser.
- Agent programs as the assistant: instead of a model, **Claude Code** or another agent program can answer. MBL runs the command line (without a shell) with the question on standard input and gives it a temporary read-only token for MBL's MCP server, which is revoked after each answer.
- Assistant chat on every page (💬 in the top bar): ask what to watch next, or what else there is with an actor. Answers stream in, conversations are kept per user, and titles from the library that an answer names get **View** and **Play**. Type a question in the command palette (Ctrl+K) and choose **Ask the assistant** to open the chat with it.
- The watch companion answers by itself: with the assistant turned on, MBL joins the player chat the first time you write or press **Comment now**, answers with the scene so far as context (title, position, chapter and dialogue up to that point), never comments past your position, and adds unprompted comments at the frequency you choose.
- Player chat: write to the companions, choose **Comments on**, **Replies only** or **Comments off**, how often they comment on their own (low, medium, high), **Comment now**, and quick questions about the scene (who is on screen, what just happened, the story so far). The chat button sits in the player's control bar and the chat shows the newest message.
- For external agents: companions get the subtitle line on screen and the recent dialogue in the live context, read the chat with `read_companion_chat`, and are woken as soon as something happens with `wait_for_companion_events` (REST: `GET /api/v1/companion/sessions/{id}/wait`). New MCP tool `find_by_person` finds titles with an actor, director or writer. There are now 81 MCP tools.

### Changed
- The first download of the web app is about 40 % smaller (149 KB → 107 KB gzip): translations for the less common languages load when one of them is chosen.

### Fixed
- MCP tools now pass on conflicts with their reason (for example that comments are turned off) instead of "internal server error", and posting a companion comment before joining the session says to join first.
- The Windows worker build and a flaky worker test in CI.
- Remote control of a browser tab (and the Cast command channel) failed with 404 when the browser's session cookie belonged to another sign-in than the page, for example after signing in on both the HTTP and the HTTPS port: cookies are shared between ports, stored sign-ins are not. The page now sends its own token when it opens the command channel.

## [1.3.9] - 2026-11-19

### Added
- Transcode workers now take real work: `mbl-worker run` proves its encoders with an FFmpeg self-test, long-polls the server and encodes HLS sessions with its own FFmpeg, uploading output as it is produced. Sessions on a worker do not use a local encoder slot. If the worker fails, is revoked or stops responding for 15 seconds, the server continues locally from the next segment.

- Storage nodes now share real folders: `mbl-node library add` shares a folder, and `mbl-node run` lists it, probes new files with its own FFprobe and serves them through URLs the server signs. Each folder becomes an ordinary MBL library; direct play is relayed by the server, transcoding reads the node file, and LAN clients can get a signed direct URL from the handover endpoint. Works on Windows and Linux.

- Remote access diagnostics check the real path from the internet: public address, the router's WAN address over UPnP, DNS of the public host names, the forwarded HTTPS port (and port 80 for Let's Encrypt), the certificate and Tailscale. The admin page shows each check with an explanation instead of raw JSON, and the tailnet address of the server.
- `mbl-cli` is included in the Debian package, the Linux tarballs, the Windows ZIP and the MSI, so the stdio configurations generated for Claude Desktop and other AI agents work after installation.

- Quick Connect approval page (**Sign in a device**, `/connect`, also `/connect?code=123456`): enter the 6-digit code a TV or app shows, see which device it is, and approve it. New `POST /api/v1/auth/quick-connect/lookup` shows the waiting device before approval.
- Profile switching: managed profiles are entered with their PIN (or directly without one) through `POST /api/v1/auth/switch-profile`. The previous session on the device ends, so returning to a full account needs its password. The profile list now shows which profiles have a PIN.
- Intro and credits markers are found automatically: after a scan, an idle background job analyses new episodes (chapters, else audio fingerprints shared within the season) and movies (chapters, else black frames with silence). Each file is analysed once; the job yields to playback.
- Webhooks are delivered: `playback.started`, `playback.stopped`, `media.added`, `library.scan_completed` and `library.unavailable`, signed with `X-MBL-Signature` when a secret is set, with one retry. Administration → Server settings has a webhook section with a Test button (`POST /api/v1/webhooks/{id}/test`).
- Radarr and Sonarr: the Requests page has a section where an administrator enters address and API key, tests the connection and picks root folder and quality profile. Approving a request then adds the movie to Radarr (looked up by TMDB ID) or the show to Sonarr (looked up through `tmdb:` so Sonarr gets its TVDB ID) and starts a search. A title already there is not added twice. If the service refuses, the request stays pending and the reason is shown. Requests become *available* once the title appears in a library. Requests can also be declined. New routes `GET/PUT /api/v1/requests/arr/{service}` and `POST /api/v1/requests/arr/{service}/test`; the API key is never returned.
- Requests approved while their download service was off can be sent later with *Send to Radarr/Sonarr/Lidarr*; the page says when nothing was sent. Diagnostic logs name the service and the error code when a connection test, save or add fails.
- DLNA media server: smart TVs on the home network find MBL over SSDP and browse the libraries an admin chooses (movies, show → season → episode, artist → album → track) with an optional maximum content rating. Files are sent as they are with byte-range seeking; Samsung gets its Matroska MIME type. Only local-network peers are answered, and DLNA is now off by default. Settings: *DLNA for TVs* in server settings (`dlnaLibraryIds`, `dlnaMaxRating`). No transcoding, cover art or subtitles for DLNA yet.
- Lidarr and music requests: requests can be for an artist or an album. The request form searches music through Lidarr (which looks up MusicBrainz), and approving adds the artist with all its albums, or only the chosen album, to Lidarr and starts a search. Lidarr uses API v1 and also needs a metadata profile, chosen after Test connection. Music requests become available when the artist (or the album under that artist) appears in a music library. New route `GET /api/v1/requests/music/search`; requests carry `musicbrainzId` and `artist`; the MCP tool `create_media_request` accepts artists and albums.
- Metadata editing for administrators: **Edit metadata** on an item page changes title, sort title, original title, year, content rating, studio, genres, tagline and summary. Changed fields are locked, so refreshing metadata keeps them; locks can be cleared one by one. Movies and shows can be matched to another TMDB entry (search, then *Use this*), and a poster or backdrop can be chosen from TMDB's images. New routes `GET/PATCH /api/v1/items/{id}/metadata`, `POST /api/v1/items/{id}/match` and `GET/PUT /api/v1/items/{id}/artwork`. Locks also cover genres and chosen artwork during automatic matching.
- Lyrics in the player: music tracks with a `.lrc` file or embedded lyrics show them under the title; synced lyrics follow playback and keep the current line in view.
- Translations cover every visible text in all 22 languages, including messages with names or numbers and the server's remote-access explanations. A test fails when a new English text has no translation.
- Remote control (**Remote control**, `/remote`): lists the devices playing for your account (browsers, Chromecast and TV apps) and controls them with play, pause, skip back and forward, stop and volume. A browser playing MBL now registers itself, so a phone can control the computer. **Play on device** on an item page starts the title on one of those devices.
- Watch companions in the player: reactions that an AI companion posts during playback appear on screen for a few seconds. The live context for companions now includes the current chapter. New `GET /api/v1/companion/sessions/{id}/reactions`.
- Music queue: **Play all** and **Shuffle** on album and artist pages, **Add to queue** on tracks, and playing a track continues through the album. The audio view shows the track position, Previous and Next, and what comes next.
- Movie night (`/matchmaker`): choose a movie or TV library, send the link, and everyone swipes Like or Pass on their own account. When everyone likes the same title, it is shown as the match. The session shows how many have joined (`memberCount`).
- Scene search (`/discover`): describe a scene and start playback right there. Administrators can index a whole library in the background (`POST /api/v1/libraries/{id}/index-scenes`, pauses during playback) and test the AI speed.
- **Previously on…** on show and season pages: a recap built only from episodes you have watched.
- **Check for missing episodes** on show pages, and a storage check for administrators on the Requests page that shows how much space deleting library files would really free when Radarr or Sonarr hardlinked them.
- Live TV channels can be edited by administrators: name, number, guide channel ID, favourite, hidden, or deleted.

### Changed
- Worker pairing reports the encoders that passed the self-test instead of a fixed NVENC list. The worker configuration defaults to `%ProgramData%\MBL\worker.json` on Windows.

- Storage nodes paired with earlier versions only reported placeholder libraries; pair them again. The node configuration defaults to `%ProgramData%\MBL\node.json` on Windows and the Windows node package now includes FFmpeg.

### Fixed
- Text in other languages was sometimes half translated ("Could not Belastning library"), because missing phrases were translated word by word. Word-by-word translation is now only used when every word is known; otherwise the English text is shown until a translation exists.
- Profile switching with a PIN also works for ordinary (non-managed) accounts that an administrator has given a PIN. Before, such a profile went to the sign-in page and never asked for the PIN. Administrator accounts still need their password.
- The MCP `create_webhook` tool suggested the event name `library.scan_finished`, which does not exist.
- The `mbl` Debian package no longer contains `mbl-worker` and `mbl-node`. They are in their own packages, and installing one of them next to `mbl` failed because both packages owned the same files.
- OAuth metadata for MCP clients contained relative URLs, which clients reject. Issuer and endpoints are now absolute, built from `server.public_url` or the request address.
- `/mcp` answers requests without valid credentials with `401` and a `WWW-Authenticate` header pointing to the protected-resource metadata, so MCP clients can start OAuth sign-in. Before, a request without credentials got `403 invalid_origin`.
- The earlier reachability test treated the server's Tailscale address as the router's WAN address and always reported CGNAT when Tailscale was running.
- MCP connections use the same network classification as the web API, including the home network reached through the public host name.
- The MCP tool `get_online_history` reports why it failed (for example that WebTV is turned off) instead of a generic error.
- The OpenAPI schema described player command fields in snake_case (`position_ms`) although the server expects camelCase (`positionMs`).
- `GET /api/v1/ai/search-scenes` was documented with its `q` and `limit` parameters in the path instead of the query.
- The storage analysis reported either 0 bytes or everything as freed. It now counts only files that have no other hardlink.
- An empty guide channel ID saved an empty string instead of unlinking the channel from the guide; empty channel names and numbers are refused.

### Security
- Quick Connect hands out the session token once and only after the code is claimed, so a used code never creates a second session. Device labels from the unauthenticated request are shortened and cleaned, and at most 50 codes can wait at once.
- Profile PIN checks (`/users/{id}/pin/verify` and profile switching) are limited to 5 attempts, then 10 per hour per profile.
- Webhook secrets are no longer returned by the API after creation.
- The node handover endpoint now requires sign-in, checks library access and uses the server's network classification instead of a client-supplied `X-Forwarded-For` header.
- Signed worker source URLs use a random key per server start instead of a fixed built-in key, which let anyone forge a token and read media files without signing in.
- The session-wide `PUT /api/v1/stream/hls/{sessionId}/segments/{filename}` upload is removed. Workers can only upload `init.mp4`, fragments and the playlist of a job assigned to them.

### Validation and limitations
- Checked on a Raspberry Pi 5: workspace tests, Clippy, web tests, OpenAPI and MCP parity. Radarr and Sonarr were tried against real services; profile switching, translations and remote diagnostics in the browser.
- Not yet tried on real hardware: the DLNA server on Samsung and LG TVs, Lidarr, worker offload on a Windows NVIDIA machine, and storage nodes on Windows.
- DLNA sends files as they are (no transcoding, cover art or subtitles). Metadata editing covers movies, shows and their fields; music metadata comes from tags.
- Workers and storage nodes paired with an earlier version must be paired again.
- Verified with the full Rust and web test suites on the Raspberry Pi 5. Remote control, movie night, scene search and the music queue are tested against the API, not on physical TVs, phones or Chromecasts.
- A browser tab that is not playing cannot be started remotely, and a browser may block sound until someone clicks in it. Companion reactions are kept in memory only. Scene search without a Hailo NPU uses the slower CPU fallback.

## [1.3.8] - 2026-11-17

### Added
- Built-in Let's Encrypt certificates (ACME HTTP-01) with automatic renewal, automatic renewal of the local-CA server certificate, and a hardened HTTPS listener that keeps serving through settings errors and reports why it could not start.
- The MBL Cast receiver is the default Cast application and is hosted from the project's GitHub Pages site. The Google standard receiver remains selectable per browser under Server Settings.
- Subtitle appearance (size, font, colour, background) in the player menu, applied in the browser and on Cast receivers, including live changes while casting.
- Quality, audio track and subtitle can be chosen on the item page before playback starts, and "Cast to TV" starts directly on the receiver without a local transcode first.
- Mini player: the back button keeps playback running while you browse MBL.
- The sign-in page tells an account holder when two-factor authentication is enabled or the code was rejected, and explains when an administrator must enable it. Nothing is revealed before the password is correct.

### Changed
- Clients on the home network that open MBL through its public hostname are classified as LAN. The server resolves its own public address from the certificate hostname and public URL. MCP connections keep their existing classification.
- Session cookies carry `Secure` on HTTPS connections; the database and backups are owner-only on Unix.

### Fixed
- Remote playback on Raspberry Pi 5 no longer fails with a validation error: the Pi decode backend only offers H.264 encoding.
- A Cast reload after a subtitle or quality change no longer pauses when the old stream goes idle, and a second press on play during Cast start-up no longer pauses the receiver.
- The Remote Access page no longer crashes on an error response and explains the LAN/tailnet restriction.
- Let's Encrypt failures show the certificate authority's reported cause.

### Validation and limitations
- Let's Encrypt issuance and the custom receiver are confirmed on a Raspberry Pi 5 with a Nest Hub. Subtitle styling on receivers, the home-network classification behind a real router and the sign-in notices have automated coverage only.
- The default receiver needs the Cast application to be published and its receiver URL to point at the GitHub Pages site; until then only registered test devices can start it.
- Subtitle font choices on Cast are limited to the receiver's generic families.

## [1.3.7] - 2026-11-14

### Added
- Server-owned Cast device profiles with a conservative 720p30 fallback for unknown receivers. Normal playback does not require a manual device-model choice.
- Optional Custom Web Receiver with capability probing and bounded diagnostics. A registered Cast application ID and receiver hosting are required to use this mode; the standard receiver remains available.

### Fixed
- Cast encoding normalizes rotation and non-square pixels and keeps output inside the receiver's resolution and frame-rate limits. HLS master metadata comes from the actual encoded initialization segment.
- Cast handoff retries once after releasing a local encoder on an explicit capacity error, preserving playback position when recovery is needed.
- Receiver loading has bounded timeouts, and local playback is silenced during handoff.
- Updated rustix to 1.1.6 for the dependency security advisory.

### Changed
- Device-specific Cast profiles can offer two bounded HLS quality levels when a recent matching hardware self-test demonstrates encoding headroom. Pi/ARM retains one level.
- Playback statistics report the server's actual quality-level count. Each encoded level consumes an encoder slot, and failed adaptive startup retries with one level.

### Validation and limitations
- Bedroom display (Google Hub) has physically confirmed picture/audio with Auto using the safe single-level profile, plus subtitle visibility and perceived audio/video sync.
- Two-level adaptive playback has automated coverage for geometry, segment alignment, resume and encoder admission. Physical ABR/WAN acceptance and sustained-load testing remain outstanding.
- The optional Custom Web Receiver has not yet been physically accepted; registration is still pending.

## [1.3.6] - 2026-11-10

### Fixed
- Chromecast remux playback uses the segment durations produced by FFmpeg and keeps published segments available for the life of the session.
- The Cast seek slider prepares playback at the selected position when the seek is committed.

## [1.3.5] - 2026-11-09

### Added
- Eligible H.264 transcodes offer two synchronized HLS quality levels for web browsers and Chromecast. The browser can also cap quality based on player size and dropped frames.
- The quality limit carries over to Google Cast and stays available during casting. The server logs how many levels the playlist offers and which level each segment belongs to.

### Fixed
- Updated bundled SQLite to 3.54.1 to address CVE-2026-119375.
- Chromecast confirms it loaded the requested media before MBL releases local playback. Adaptive Cast prepares the initial fragment and the resume fragment at both quality levels.
- Player controls wrap on narrow screens. Subtitle and speed menus and the diagnostics panel fit within the mobile viewport.

## [1.3.4] - 2026-11-08

### Added
- The hardware page warns when the NVIDIA driver is too old for FFmpeg's NVENC API and shows the installed and required driver versions when available.
- Cast diagnostics include subtitle selection, paused progress reports, and receiver playback errors. Failed HLS rendition requests are logged on the server.

### Fixed
- Windows now throttles FFmpeg when it runs ahead of the HLS client, reducing cache usage during playback and while paused.
- Switching Cast subtitles or audio tracks reloads replacement HLS streams at the position the server prepared. If the receiver unloads the media after an error, MBL keeps the last playback position.
- Hardware self-tests replace old results so checks for backends that are no longer tested disappear from the report.

## [1.3.3] - 2026-11-08

### Changed
- Libraries shows a row of recently added media for each library, with folder paths tucked into administrator details.
- Up Next advances past the furthest completed episode and leaves an in-progress episode in Continue Watching.

### Fixed
- Browse, search and playback suggestions skip series, seasons and episodes without an available video file. Episodes can share a file.
- Windows MSI waits for the service to stop before replacing files and reports service management failures. The CLI waits for service transitions and distinguishes access denied from an already removed service.

## [1.3.2] - 2026-11-08

### Added
- Admin diagnostics combines recent MBL server events, browser API and playback events, and Chromecast activity. Filter by source, level or text and copy matching events as JSON.
- Library pages show whether a scan is queued, running, complete or failed, along with its job number, progress and any reported error. The library refreshes when the scan completes.
- Administrators can restart MBL from Server Settings and see when it comes back online.

### Changed
- MBL now stands for Media Box Lounge. Package names, service names and integration identifiers keep their existing values.

### Fixed
- A scan cannot report success or update the last scan time when every library folder is unavailable.
- Playback reports an actionable connection error when the startup request fails, and series pages without playable files skip the playback preview.
- Windows hardware reports use the host's RAM and detected NVIDIA adapter. Encoder self-tests verify that FFmpeg actually processes frames and keep the first useful failure details.
- Playback startup logs omit signed stream URLs.

## [1.3.1] - 2026-11-08

### Added
- Bundled static Gyan.FFmpeg essentials (`ffmpeg.exe` and `ffprobe.exe`) directly in the Windows MSI installer and standalone Windows ZIP packages, eliminating manual FFmpeg installation for library scanning, audio probing, and video transcoding.
- Automated GitHub release update checker:
  - New backend endpoint `GET /api/v1/system/update` querying GitHub releases with a 15-minute in-memory cache and recommended download asset matching the running OS and architecture.
  - Interactive "Software Updates" status card in *Admin → Settings* displaying current version, update notifications, direct platform download button, and a manual "Check for Updates" button.
- Windows platform profile and memory detection:
  - Host platform detection identifies NVIDIA GPUs (e.g. GeForce RTX 4060) via driver tools.
  - System health report reads total physical RAM on Windows using `GlobalMemoryStatusEx`.

### Fixed
- Library scanner error on fresh Windows installations caused by missing FFmpeg binaries in PATH.

## [1.3.0] - 2026-11-08

### Added
- Installable web app for phones and tablets, with a responsive layout and app-shell caching.
- Interface translations for 23 languages, including Tagalog, Cebuano and Waray.

### Changed
- The web interface has updated navigation, consistent menus and controls, and reduced-motion-aware view transitions.
- The web player prefetches HLS fragments and can feed them to the decoder during download. Its back buffer retains up to 30 seconds for short backward seeks.
- Direct Play and HLS file responses use 128 KiB read buffers. HLS responses stream from disk without loading the entire file into memory first.
- HLS sessions track published fragments per rendition in memory, reducing disk work while waiting for segments during playback and Cast preparation.
- The web player reports browser codec support for HEVC, AV1, AC-3 and E-AC-3. Playback and its preview use separate capabilities for direct files and HLS.
- HLS remux sessions for local playback prepare the fragment at the resume position, avoiding a second FFmpeg launch for the first request.

### Verified
- Physical Chromecast playback on Bedroom TV with three synthetic clips covering Direct Play, HLS with AAC, and HLS with E-AC-3 converted to AAC stereo.

## [1.2.3] - 2026-11-04

### Added
- Native Hailo-8 / Hailo-8L / Hailo-10H NPU runtime (`HailoNativeRuntime`) with cooperative `VDevice` sharing (Frigate-safe low priority), COCO NMS parsing, and real FFmpeg keyframe extraction for scene indexing.
- Direct HailoRT GenAI support: `VLM` scene descriptions, on-device `LLM` recap fallback and `Speech2Text` (Whisper) transcription, plus discovery of Hailo Model Zoo GenAI v5.5.0 models.
- Live Hailo telemetry (firmware, temperature, NNC utilization, RAM, voltage), NPU self-test, and Frigate co-tenant detection fix.
- Interactive `.hef` model picker in *Admin → Hardware* with hot-reload of NPU sessions; `GET /api/v1/system/browse?ext=` file filtering and `hailo_*_hef_path` system settings.
- Android client server prerequisites (M11.1 S1–S7):
  - mDNS/DNS-SD announcement as `_mbl._tcp.local.` (disable with `server.mdns = false`).
  - Stable `serverId` in `GET /api/v1/system/info` and a public `GET /api/v1/system/endpoints` listing LAN, tailnet and public URLs plus the HTTPS CA fingerprint.
  - Built-in `android-exoplayer` client profile.
  - Offline downloads: `POST /api/v1/items/{id}/downloads` (`original`, `universal_1080p`, `universal_720p`), `GET /api/v1/downloads`, `GET`/`DELETE /api/v1/downloads/{id}` and a resumable `GET /api/v1/downloads/{id}/file`.
  - Offline progress sync with last-write-wins timestamps: `POST /api/v1/users/me/progress/sync`.
  - Synced lyrics from `.lrc` sidecars or embedded tags: `GET /api/v1/items/{id}/lyrics`.
  - Account self-deletion (`DELETE /api/v1/users/me`, password required) with a *Delete account* section on the account page.

## [1.2.2] - 2026-11-02

### Added
- Interactive Windows MSI installer wizard (`WixUIExtension`) with installation directory selection (`InstallDirDlg` / **Change...** button) and customizable feature tree (`CustomizeDlg`) allowing optional toggling of the Windows Background Service (`ServiceFeature`), Distributed Transcode Worker, Federated Storage Node, and MBL TV Client.
- Native Win32 Service Control Manager (SCM) dispatcher (`StartServiceCtrlDispatcherW` / `SetServiceStatus`) in `mbl-server` (`--service` and `mbl-server service install|uninstall|start|stop|run`), plus a Start Menu shortcut for console mode.
- WebTV streaming provider and payment tier classification (`paid`, `freemium`, `free`, `info`) with visual badges and safe external site links (`🌐 Open`) across all search results.
- Dual-tab WebTV source view (*Verified Sources* vs *All Search Hits*) with structured `[WebTV]`/`[OnlinePlayer]` browser logging and `mbl::online` server tracing.
- Google Cast integration for WebTV online playback (`OnlinePlayer.tsx`) with URL token propagation (`?token=`) across HLS manifests and segments.
- Build and git version metadata (`git_commit`, `build_time`) exposed via `GET /api/v1/system/info`, startup logs, sidebar footer, and Server Settings.

### Fixed
- Fixed Windows MSI installer hang at *"Starting services"* (Error 1053 / 1920) by replacing blocking `<ServiceInstall>`/`<ServiceControl Wait="yes">` with native Win32 SCM status reporting and non-blocking custom service actions.

## [1.2.1] - 2026-11-01

### Added
- Active MQTT background bridge connecting dynamically to configured brokers with automatic Home Assistant MQTT Discovery for server status, active playback sessions, and media player entities.
- Full two-way Home Assistant control: dispatching `PLAY`, `PAUSE`, `STOP`, `SEEK <seconds>`, and `VOLUME <0-100>` commands directly to registered players and active playback sessions.
- Continuous player telemetry and rich JSON attributes (media title, season/episode, timecode position, duration, volume) published to `<prefix>/player/<id>/state` and `<prefix>/player/<id>/attributes`.
- Dynamic MQTT broker connection lifecycle driven by SQLite settings changes without requiring server restarts.
- Built-in HTTPS listener and TLS certificate manager supporting three certificate modes: MBL Local CA (with SANs for LAN IPs and hostnames), Tailscale HTTPS (`*.ts.net`), and ACME / Let's Encrypt / custom PEM.
- Comprehensive documentation for media library folder permissions across Linux POSIX ACLs (`setfacl`) and Windows NTFS (`icacls`), plus a dedicated guide for HTTPS and TLS certificates (`docs/book/src/tls-certificates.md`).

### Fixed
- Fixed HTTP/2 pseudo-header `:authority` handling in session CSRF validation, resolving 403 Forbidden errors during browser playback over HTTPS.
- Fixed Google Cast receiver stalls on HTTPS setups by rewriting private LAN media URLs to local HTTP (`8420`), accommodating Chromecast's fixed root certificate store.

## [1.2.0] - 2026-10-31

### Added
- Standardized branding to **Media Lounge Box (MBL)** across web titles, navigation layout, and DLNA device definitions.
- Home Assistant MQTT automation settings in Server Settings (`mqttEnabled`, `mqttBrokerUrl`, `mqttUsername`, `mqttPassword`, `mqttTopicPrefix`) with media player entity auto-discovery, telemetry, and remote control commands.
- DLNA UPnP configuration in Server Settings (`dlnaEnabled`, `dlnaFriendlyName`) for SSDP broadcasting and smart TV ContentDirectory streaming.
- Ready-to-copy configuration snippets for **Google Antigravity**, **Hermes Agent** (co-watching companion), and **OpenClaw** in the MCP Token Wizard (`AiAgents.tsx`).
- TMDB search endpoint (`GET /api/v1/system/tmdb/search`) and interactive TMDB search with poster previews in Media Requests (`Requests.tsx`), making manual TMDB ID entry optional.
- Direct MP4 remux delivery for Google Cast with H.264 video copy, stereo AAC 192 kbps audio, and upfront faststart indexing, enabling stutter-free Chromecast playback on high-bitrate media.
- Real-time subtitle selection and toggling on Google Cast during playback via `media.editTracksInfo` without requiring session disconnect.
- Server Settings page (`/admin/settings`) in web GUI with TMDB API key management, live API connection test, key removal, and setup notification banners in Libraries and Setup.
- Dynamic TMDB API key synchronization from SQLite settings repository across background metadata worker jobs without server restart.
- End-to-end request logging across streaming routes and playback lifecycle, capturing client IP, user agent (identifying Chromecast CrKey vs browsers), range requests, byte counts, and response latency.
- Local Cast diagnostic timeline in player statistics with receiver/media states, negotiation status, SDK errors, masked JSON copy and bounded per-attempt memory retention.
- Online player with login-bound unencrypted VOD HLS relay, bounded validated playlists/segments and real first-segment decoding before playback. Unsupported encrypted/live/ranged/external-track playlists fail explicitly.
- Per-account online viewing history and resume, recent-item controls, completion handling, profile/logout/expiry checks and media cleanup. Preview remains available separately. Added MCP `get_online_history` (78 admin, 33 read, 38 read+library tools).
- WebDrama search settings allow an administrator to select a public HTTPS SearXNG JSON endpoint. Search ranking uses title and viewing signals; matching personal indexed sources remain available with a warning during provider failures.
- Real WebDrama internet title search via Mwmbl, with manual public-source checks, per-user persisted series/season/episode metadata from JSON-LD and checked episode links. Search coverage depends on the external index; hits are not assumed to be streaming pages.
- Bounded FFprobe/FFmpeg media checks and browser previews for exposed direct media, with honest unchecked/restricted/external-player/error states. Preview rechecks the source and reports Playing only after the browser starts; unified library history and site-specific extraction remain pending.
- Authenticated online search/inspection REST endpoints and equivalent MCP tools. MCP now exposes 78 admin tools (33 read, 38 read+library); restricted profiles and private/reserved source destinations are denied.

### Fixed
- Revoked API tokens no longer persist as active in the AI agent administration table (`WHERE revoked_at IS NULL`), displaying a distinct "Revoked" badge and removing active revocation controls.
- Google Cast playback stall and freeze resolved by providing explicit `Content-Length` and `Accept-Ranges: bytes` headers on segments and playlists, avoiding chunked transfer buffering failures on Fuchsia decoders.
- RFC 8216 target duration violation fixed for copied video in HLS manifests by using `#EXT-X-TARGETDURATION: 10`, matching variable keyframe GOP durations.
- Subtitle track bounds (max 8) on Chromecast CAF receiver to prevent memory exhaustion and player crashes when casting media with numerous embedded subtitle streams.
- Google Cast handoff releases the local media source and blocks local restart while connecting; native Remote Playback retains its media element. Cast diagnostics now include local pause/readiness/position to distinguish sender audio from receiver playback.
- HLS audio encoding honors the negotiated device channel limit instead of retaining up to six channels for stereo-only receivers, including when audio synchronization is enabled.
- Series and season navigation opens their contents instead of attempting to play container objects; detail/home watch state refreshes after player stop is saved.
- Cast playback requests send whole millisecond start positions and explicitly describe MBL HLS audio/video segments as fragmented MP4, avoiding invalid JSON start positions and the receiver's MPEG-TS default. Physical receiver acceptance remains in progress.
- WebDrama source inspection selects the page's main episode/movie, including JSON-LD graph references, and no longer borrows media from related episodes. Native HTML video/source links are recognized conservatively and must pass real media checks; ambiguous players and HLS are not approved as direct playback.
- Library folder selection now shows server errors and access guidance, supports manually entered paths with server validation, and prevents stale or timed-out requests from replacing newer input. Selecting an entire filesystem warns about system files and overlapping libraries; save failures show the actual REST error.
- Library dialogs support initial focus, Escape, focus restoration and scrolling on smaller screens.
- Built-in demo plugin catalogues explicitly show unavailable playback instead of claiming to play a sample entry. Catalogue loading has visible errors, retry, cancellation and protection against stale feed responses.
- API documentation is linked from settings and the command palette. Mobile settings include agent, hardware and node administration; the palette includes nodes and media requests.

## [1.1.0] - 2026-10-29

### Added
- Account security page for TOTP setup/verification/disable and viewing/revoking login sessions; the login form accepts two-factor codes.
- Remote-access administration for server status, policy, WAN bandwidth limits and existing diagnostics.
- Basic collection/playlist web management: create, browse, rename, delete and add/remove permitted media.
- MCP now exposes 75 administrator tools (30 read and 35 read+library), including confirmed/dry-run DVR recovery.
- Explicit recovery of saved failed/interrupted DVR media as a playable partial snapshot, with REST/MCP previews, profile checks and web controls.
- Radio DVR recordings use the normal player with an audio view, track metadata, history and profile restrictions. DVB subtitles and multiple audio languages are preserved in broadcast recordings.
- Read-only canonical DVR previews shared by REST and MCP, plus a configurable free-space reserve and per-recording size cap.
- Playable partial DVR recordings with clear library labels, error details, retry/filter controls, and retention of all saved recordings.
- Profile-aware Live TV and guide filtering, programme-bounded playback for age-limited profiles, and clear channel availability and programme-end controls.
- Profile-aware DVR scheduling, recurring series matching after guide imports, season/episode controls, and owner-scoped keep-latest/delete-after-watched retention with active-playback protection.
- Completed DVR recordings open in the normal player with resume/history and real probed media metadata. A managed TV recordings library applies existing library and rating restrictions; older valid files are indexed at startup.
- Audio track selection during playback, with source track metadata and selected audio/burned-subtitle indices in playback diagnostics.
- Subtitle choices that renegotiate image/burned tracks and preserve Off, audio, quality and pause state across stream changes and Google Cast.
- Real video seek previews on the player timeline, generated as idle background work after video scans and on cache misses. Short clips and partial intervals are supported; failed decoding produces no synthetic images.
- Audio sync changes preserve the current stream and saved setting if server negotiation fails; Cast retains its active receiver when negotiation is rejected.
- Owner-scoped playback diagnostics in REST and MCP, with HLS backend/process/throttling/restart status in the player statistics panel.
- Photo library timeline with date pagination, authenticated image viewer and slideshow.
- Optional automatic next-episode playback on Google Cast, triggered only by completion of the current media load.
- Up Next episode selection across season boundaries, with manual start and optional automatic continuation for the current local playback chain.
- Player quality limits and signed server audio synchronization (−10 to +10 seconds), preserved across quality changes and Google Cast negotiation.
- API token network selection and visibility of LAN/Tailscale/WAN restrictions in the agent administration page.
- Administrator invitation management and public invitation registration page.
- Administrator profile permissions dialog for library access, managed profiles, age restrictions and PIN management.
- Media requests page with authenticated request submission, status and administrator approval controls.
- Account history import from Plex/Jellyfin JSON, with validation, import results and unmatched titles.
- **Milestone M12: Chromecast & Remote Playback Support:**
  - Google Cast Web Sender SDK integration (`web/src/utils/cast.ts`) with automatic receiver handshake (`CC1AD845` Default Media Receiver).
  - W3C Remote Playback API fallback for compatible browsers and remote displays.
  - Video player Cast control button `[⎚]` in `web/src/components/Player.tsx` with dedicated active Cast overlay and remote play/pause/seek/volume synchronization.
  - Integration with server `PlayerRegistry` (`POST /api/v1/players` and `DELETE /api/v1/players/{id}`) reporting live Chromecast telemetry and presence.
  - REST endpoint `DELETE /api/v1/players/{id}` for immediate unregistration on disconnect.
  - mdBook guide documenting Chromecast and Remote Playback behavior and limitations in `docs/book/src/chromecast.md`.
  - Comprehensive integration test suite in `crates/mbl-server/tests/m12.rs`.

### Fixed
- Protected library/rating content is filtered from collections and public playlists, including counts, item IDs and additions.
- Setting up TOTP cannot reset an already enabled second factor. Profile selection requires real account authentication instead of a local placeholder PIN.
- Library pagination loads beyond the first 200 items; search and command-palette results reject stale responses.
- Item details reload correctly on navigation, selected media/audio/subtitle versions reach playback, and an explicit part ID must belong to its requested item.
- Start from beginning sends an explicit zero position; late session responses and media changes cannot retain an abandoned player.
- Watch-state, Live TV mutations and worker administration report HTTP errors instead of false success.
- EPG windows/positions use consistent millisecond timestamps; DVR overlap checks include all channels and requested padding on the same tuner.
- WAN bandwidth allocation respects budgets below 1.5 Mbps, treats zero as unlimited and avoids overflow.
- Subtitle burn-in handles Windows drive paths, apostrophes and filter syntax characters without losing filenames during FFmpeg parsing.
- Windows Live TV HLS keeps its initialization fragment beside the playlist instead of writing it outside the session directory.
- Windows CI uses the real FFmpeg executables directly, preserving encoder cancellation and eliminating leaked test processes.
- DVR deletions retain their cleanup intent across crashes and file locks; tombstones are pruned only after known recording files have been removed.
- Copied AAC from transport streams is converted from ADTS to MP4 headers, fixing intermittent HLS startup/muxing failures without re-encoding audio.
- HLS master playlists advertise the actual video codec for copied streams and audio-only codecs/bitrate for radio. Copied HEVC fragments use the matching hvc1 sample entry.
- Retrying failed/partial DVR preserves its owner and surviving series retention policy, rechecks current profile permissions, and reviews inherited deletion settings before scheduling.
- Early DVR EOF no longer reports a full recording solely from FFmpeg success. Capture stops at its scheduled end, valid source-error output is preserved, and permissions are rechecked after probing.
- Live media links stop working after logout, login expiry or profile changes, including reused session IDs. Non-admin channel/tuner responses hide raw source URLs, and terminal live errors flush buffered playback.
- DVR jobs recheck current profile and guide permissions; catalogue PG filters no longer expose unknown rating labels that the playback policy rejects.
- Cancelled DVR airings no longer reappear automatically; explicit retry uses a new file ID. Conflicts are visible, duplicate requests respect tuner capacity, and completed recordings survive source removal. Shared viewers cannot delete another profile's recordings or rules.
- DVR duration now reflects media timestamps rather than recording job wall time. Scheduling preserves guide ratings/descriptions, completed-recording deletion removes its saved file and catalogue entry, and partial/invalid/outside-root recordings are excluded from publication.
- Live TV now uses a server-owned HLS relay with deinterlacing and browser-compatible H.264/AAC, sharing encoder capacity with VOD and tuner capacity with DVR.
- Live channel changes wait for cleanup; cancellation, source errors, expired leases, disk pressure and shutdown release owned media processes and temporary files.
- DVR reports conflicts with active live reservations and removes cancelled partial files. Unimplemented virtual-channel playback is disabled in the interface.
- Local HLS errors use limited retries with backoff and a recovery deadline. Failed master manifests reload correctly; permanent HTTP and decoding errors offer a manual restart.
- Failed streams release their server session before retrying, preserving position, tracks, quality, audio sync and pause state. Initial negotiation and native media failures also offer Retry.
- Stale player callbacks and retry timers cannot affect replacement media or Cast. Manifest recovery respects pauses and catches synchronous startup errors.
- Periodic HLS cleanup, ahead throttling and quota enforcement now run throughout the server lifecycle. Shutdown closes admission and waits for media processes and temporary directories to be removed.
- Paused and buffering players renew their session leases; abandoned sessions release playback metadata and WAN allocations without overwriting newer watch progress.
- Expired local streams offer a restart at the same position and settings. Heartbeats have a bounded timeout and are cancelled on close; unplayed local starts remain buffering until playback actually begins.
- Playback changes wait for a readable direct source or complete initial HLS media before replacing the current stream. Failed, timed-out or cancelled starts release candidate processes and capacity.
- Stream changes use the latest playback position, pending starts are aborted when the player closes, and unconfirmed startup candidates do not create watch history.
- Stopped HLS sessions cannot restart through late requests; partial failed output and stale future segments no longer masquerade as complete replacement media.
- ASS/WebVTT target selection, embedded subtitle ordinal mapping and validated external subtitle file burn-in. Invalid track indices are rejected in REST and MCP.
- HLS playback of videos without audio, correct audio codec declarations and real playlist duration for short clips.
- Optional title lookup no longer blocks Cast loading; native Remote Playback cannot accidentally close the current session to load unsupported new media.
- Trickplay preview numbering, source/cache invalidation, age restrictions and library-root checks; preview images use authenticated private responses.
- Idle analysis pauses preserve retry attempts, thermal checks read the host sensors by default, and Cast overlays no longer cover player controls.
- Cast statistics no longer display stale local video metrics; local buffer measurements respect gaps and resolution changes.
- Photo timeline counts honor library and age restrictions; original photos are served with image MIME types.
- Episode changes wait for in-flight session cleanup; player shortcuts no longer override focused form controls.
- Failed playback renegotiation no longer stops the user's previous HLS sessions to free capacity. Concurrent starts cannot exceed transcode admission limits.
- Missing HLS/FFmpeg support returns an error instead of a nonfunctional stream URL.
- Stored night mode is applied when local playback starts.
- French and Spanish language preferences can now be saved.
- Token revocation and clipboard failures are reported; snippet failures retain an already created token.
- Invitation redemption now creates the account, grants permissions and consumes the single-use link in one transaction. Invitation codes are no longer logged.
- Explicit null now clears an existing profile age restriction; omitted permissions remain unchanged.
- Cast progress/stop now use receiver position; canceled connection restores local playback.
- Receiver state uses documented SDK events, preserves zero volume and routes seek/mute/volume controls remotely.
- Cast disconnect unregisters after pending heartbeats; closing during connection cannot leave a late active session.
- Media routes provide CORS/preflight for receiver requests while preserving existing stream access checks.
- Chromecast documentation now records remaining receiver-profile, track-selection and command-transport limitations; physical device acceptance is pending.
- **Plugin Toggle & Re-enable Bug:**
  - Fixed frontend bug in `web/src/pages/LiveTv.tsx` where plugin toggle previously passed hardcoded `true`, permanently disabling plugins once toggled off.
  - Added `enabled: bool` field to `PluginManifest` and hooked `list_plugins()` to query the SQLite `plugin_configs` table so manifests always reflect real database status.
  - Added status badge (`Active` vs `Disabled`) and dynamic button label (`Enable` / `Disable`) with conditional feed browsing.
- **Player Registry Serialization:**
  - Added `#[serde(default)]` to `PlayerInfo.last_seen_at` in `crates/mbl-service/src/players.rs`, preventing 422 Unprocessable Entity errors during player heartbeats and registration.

### Verification and packages
- Regression baseline: 388 Windows Rust tests and 412 Linux Rust tests pass without skips; Windows reports no leaked test processes. The web suite passes 155 tests.
- Packaging requires successful CI for the exact release commit. Workspace lint, SQLx, OpenAPI, tokens and API/MCP checks are part of the verified workflow/tooling.
- Linux x86_64 and ARM64: Debian packages and standalone tarballs for the server, worker and node; GNU/Linux binaries are built on Debian 12 and checked for glibc 2.36 compatibility.
- Windows x86_64: 64-bit MSI, server/TV/worker/node ZIP, and separate worker/node ZIPs. The web client is embedded in the server.
- All 16 packages have SHA-256 checksums. Upload size/digests are checked before the complete release is published.

### Known limitations
- Physical Chromecast/tuner/WAN acceptance remains outstanding; automated integration tests do not certify every receiver or broadcast format.
- New M11 mobile/TV/VR client work remains on hold; existing mbl-tv packaging is retained. Virtual-channel playback is disabled until its full media transition path is implemented.
- Broader DVR transport/subtitle profiles and archive-wide storage quotas remain follow-up work.
- Hailo scene-analysis status is documented as CPU heuristics; production NPU inference is not claimed by this release.

## [1.0.0] - 2026-10-26

### Added
- Milestone M10: Hardening → v1.0.0:
  - Formal STRIDE Threat Model documentation (`docs/threat-model.md`) defining trust boundaries, asset classifications, and mitigation strategies across 4 trust zones.
  - Security hardening: Webhook URL protocol validation enforcing strict `http://` and `https://` schemas; DoS upload limits (50 MB) on M3U and XMLTV payloads; path traversal rejection in worker streaming source endpoints.
  - Property-based fuzzing and libfuzzer campaign (`fuzz/`): targets for media parser, NFO parser, streaming XMLTV, M3U playlists, shell escaper, and HLS master/media playlists.
  - Comprehensive performance benchmark report (`docs/benchmarks.md`) validating SLA metrics against PLAN §21 (scanner throughput > 500 files/s, direct play TTFF < 250 ms, zero-CPU playhead math < 0.02 ms, server idle memory 42.4 MB on Pi 5).
  - Complete mdBook documentation site (`docs/book/`) covering architecture, installation (Linux, Docker, Raspberry Pi 5, Windows), hardware acceleration, remote access with Tailscale, distributed nodes & workers, Live TV & DVR, media breadth, MCP integration, AI companions, migrations, backups, and troubleshooting.
  - Plex and Jellyfin watch history and playback state migration services (`ImportService`), REST endpoints (`POST /api/v1/import/plex`, `POST /api/v1/import/jellyfin`), and MCP tools (`import_plex_history`, `import_jellyfin_history`).
  - Comprehensive 5-language internationalization: full translations across English (`en`), Swedish (`sv`), German (`de`), French (`fr`), and Spanish (`es`) with 100% key parity and vitest test coverage.
  - Standalone release packaging for `mbl-worker` and `mbl-node` in `.github/workflows/release.yml` (.deb, .tar.gz for x86_64 and arm64, standalone Windows zip archives with readmes and systemd units).
  - MCP agent evaluation scenario suite in `evals/mcp/*.yaml` with automated scenario runner in `crates/mbl-mcp/tests/evals.rs`.
  - Expanded MCP admin toolset to 74 tools with 100.0% parity against OpenAPI 3.1 specification.

## [0.8.0] - 2026-10-26

### Added
- M9 Live TV, Channels and Online Streaming Plugins:
  - HDHomeRun tuner discovery on local network via UDP broadcast (`255.255.255.255:65001`), device inspection, lineup synchronization, and channel mapping.
  - M3U and M3U8 playlist parser (`#EXTM3U`, `#EXTINF`) extracting `tvg-id`, `tvg-logo`, `tvg-chno`, callsigns, and stream URLs.
  - Streaming XMLTV parser (`parse_xmltv_streaming`) with chunked event reading via `quick-xml`, parsing programme schedules, titles, descriptions, genres, ratings, and `xmltv_ns` season/episode numbering.
  - Live playback engine (`GET /api/v1/livetv/stream/{id}`) with tuner concurrency tracking and conflict management.
  - DVR recording scheduler (`/api/v1/livetv/recordings`, `/api/v1/livetv/rules`) supporting one-off recordings, series rules with new-only and season filters, pre/post-padding, tuner conflict checks, and retention keep policies.
  - Two-axis EPG TV Guide grid API (`/api/v1/livetv/epg`) with now/next program tracking and guide search (`/api/v1/livetv/epg/search`).
  - Online media streaming plugin provider framework (`mbl-plugins` / `PluginService`) with built-in feeds for YouTube, Spotify, and Web/K-Drama, item browsing, and stream resolution mapped to `ItemSummary`.
  - Virtual 24/7 Linear TV channels (`/api/v1/livetv/virtual-channels`) with mathematical zero-CPU live playhead calculation (`/api/v1/livetv/virtual-channels/{id}/playhead`) and rolling synthetic EPG generation.
  - SolidJS Live TV UI (`/livetv`) featuring 4 tabs: Interactive 2-axis EPG TV Guide with program detail modal & DVR schedule buttons; Tuners & Sources management with HDHomeRun auto-discovery and M3U/XMLTV import modals; DVR Recordings & Series Rules management; and Virtual 24/7 Channels with live playhead progress & online Streaming Plugins browser.
  - 5 new MCP tools (`search_guide`, `list_recordings`, `schedule_recording`, `create_series_rule`, `cancel_recording`), expanding the admin toolset to 72 tools with 100% OpenAPI coverage parity.

## [0.7.0] - 2026-10-26

### Added
- M8 Distributed nodes (Transcode workers & Remote library nodes):
  - Worker protocol specification (`docs/worker-protocol.md`) and typed data structures (`WorkerJobSpec`, `WorkerCapabilities`, `WorkerHeartbeat`, `WorkerControl`) in `mbl-core`.
  - Distributed transcode worker CLI binary `mbl-worker` with pairing code registration, hardware capability probing via `mbl-hwaccel`, periodic heartbeat loop, and pause-while-gaming logic.
  - Signed source media range chunk streaming (`/api/v1/stream/worker/source/{partId}`) with HMAC-SHA256 source tokens (`WorkerSourceTokenClaims`) guarding against directory traversal.
  - Encoded segment upload endpoint (`PUT /api/v1/stream/hls/{sessionId}/segments/{filename}`) storing chunks directly in the central server's session directory for zero-latency client serving.
  - Scheduler integration with Wake-on-LAN (UDP magic packet on port 9) to awaken sleeping GPU workers, idle worker selection, and seamless local fallback on worker loss.
  - Batch offload support for optimized versions, trickplay scrubbing sheets, and intro analysis with worker time windows and dry-run estimation.
  - Windows worker tray application support with pause-while-gaming GPU load threshold detection.
  - Admin Web UI for distributed nodes (`/admin/workers`) featuring pairing code modals for workers and storage nodes, active session and capability views, and Wake-on-LAN and revocation controls.
  - 5 new MCP tools (`list_workers`, `wake_worker`, `pair_worker`, `revoke_worker`, `list_remote_nodes`) expanding the admin toolset to 67 tools with 100% OpenAPI coverage parity.
  - Standalone Library Node daemon `mbl-node` for federated storage (NAS, remote mini-PCs, or secondary servers) with one-time pairing and periodic delta catalog synchronization (`POST /api/v1/nodes/{id}/sync-catalog`).
  - Remote Node Streaming & Smart Handover (`GET /api/v1/nodes/{id}/stream/handover/{itemId}`) detecting client IP to grant direct local play handover URLs on LAN subnets while maintaining relay fallbacks for WAN connections.

### Changed
- Package the standalone `mbl-worker` and `mbl-node` binaries in Debian and Windows MSI/ZIP releases.

## [0.6.0] - 2026-10-26

### Added
- M7 Media breadth:
  - Music scanning (`mbl-scanner`) with `lofty` metadata extraction (artist, album, track, disk, lyrics, ReplayGain, MusicBrainz IDs) and rate-limited MusicBrainz + Cover Art Archive client (`mbl-metadata::musicbrainz`).
  - EBU R128 audio loudness analysis (`mbl-analysis::loudness`) and progressive audio transcode streaming endpoint (`/api/v1/stream/audio/{partId}` in Opus, AAC, or MP3 with direct stdout piping).
  - OpenSubsonic API compatibility layer (`/rest/*`) supporting standard Subsonic mobile and desktop apps (Symfonium, Feishin, DSub, etc.).
  - Photos timeline and EXIF extraction (`mbl-scanner`, `/api/v1/libraries/{id}/timeline`) grouping photos by year and month.
  - Collections and Playlists (`/api/v1/collections`, `/api/v1/playlists`) with automatic and manual item curation.
  - Item metadata field locking (`item_metadata_locks`) preventing automatic scrapers from overwriting manually verified fields.
  - OpenSubtitles REST client (`mbl-metadata::opensubtitles`) for automatic and on-demand subtitle retrieval.
  - DLNA / UPnP Media Server (`mbl-remote::dlna`) with root device description XML, ContentDirectory DIDL-Lite browse trees, and Smart TV renderer profiles (Samsung, LG WebOS, Sony Bravia).
  - Player Registry and Remote Control (`mbl-service::players`, `/api/v1/players`) tracking web, TV, DLNA, and Cast players.
  - Webhook dispatch system (`/api/v1/webhooks`) with HMAC-SHA256 signature verification for cinema automation and notification bots.
  - Home Assistant MQTT Integration (`mbl-remote::mqtt`) with MQTT Discovery payloads for media players and diagnostic sensors, plus playback lifecycle event triggers.
  - AI Watch Companion protocol (`mbl://sessions/{id}/live-context`, `/api/v1/companion/sessions/{id}/*`) enabling AI agents (e.g. Hermes) to co-watch movies with users, receive live VTT dialogue cues, send commentary reactions, and explain scenes.
  - Subtitle Auto-Sync (`mbl-analysis::subsync`) with voice energy envelope detection and dynamic programming alignment for drifting subtitles.
  - Scene X-Ray on Pause, Spoiler-Free "Previously On..." AI recaps bounded strictly by watch history, Binge Sleep Guard, and shareable clip/GIF creation logic.
  - Movie Night Matchmaker ("Swipe to Match") real-time session engine (`/api/v1/matchmaker/sessions`).
  - Native Media Requests (`/api/v1/requests`) with Radarr/Sonarr integration, missing episodes inspector, and hardlink-aware storage analysis (`st_nlink`).
  - 20 new MCP tools (expanding total tool count to 62, 100% OpenAPI coverage parity), 5 new prompt templates (`diagnose_playback`, `library_health_check`, `optimize_for_remote`, `weekly_report`, `curate_collection`), and `resources/subscribe` live streaming.
  - Windows WiX MSI packaging script (`packaging/windows/build-msi.ps1`) and GitHub Actions release workflow integration producing `mbl-setup-x64.msi`.

## [0.5.0] - 2026-10-26

### Added
- M6 Users, sharing, remote access, and Windows:
  - Per-user library access control lists (`user_library_access`) enforced via `ItemFilter` across all items, search, and playback routes, treating unpermitted libraries as 404 Not Found.
  - Managed user profiles with parental PIN protection (Argon2id) and age content-rating ceilings (G, PG, PG-13, R, NC-17, TV-MA).
  - Share invites (`invites`, `POST /api/v1/invites`, `GET /api/v1/invites/inspect/{code}`, `POST /api/v1/auth/register-invite`) with expiration, pre-assigned library access, and content rating ceilings.
  - Time-based One-Time Password (TOTP) 2FA (`totp-rs`, RFC 6238) via `/api/v1/auth/totp/setup`, `/verify`, `/disable`, strictly required for administrators connecting over WAN.
  - Network classification (`mbl-remote::network`) distinguishing LAN subnets, Tailscale CGNAT ranges (`100.64.0.0/10`), Loopback, and WAN, with trusted proxy forward header resolution (`X-Forwarded-For`).
  - Remote bandwidth management (`mbl-remote::bandwidth`) with per-client throughput feedback and fair-share allocation under the server's WAN upload limit.
  - Tailscale integration (`mbl-remote::tailscale`) with LocalAPI client for node status, MagicDNS names, cert retrieval, and loopback-verified identity authentication (`POST /api/v1/auth/tailscale`) with spoofing rejection.
  - CGNAT reachability diagnostics (`mbl-remote::reachability`) recommending Tailscale vs. Port-Forwarding/TLS.
  - Admin endpoints guarded by default against WAN connections (`admin_lan_only` policy).
  - Windows packaging: WiX MSI installer (`packaging/windows/mbl.wxs`) with Server, Worker, and TV Client components, Windows service and tray icon support, bundled FFmpeg, Windows Firewall rule, and `winget` manifest (`packaging/windows/mbl.yaml`).
  - Docker images: multi-arch Dockerfile (`packaging/docker/Dockerfile`), VAAPI and NVIDIA hardware-accelerated variants, and `docker-compose.tailscale.yml` with Tailscale sidecar.
  - MCP mutation framework: `MutationOpts { dry_run, confirm }` on all state-modifying tools, requiring explicit confirmation or MCP elicitation for destructive operations.
  - 15 new MCP tools across `Users`, `Remote`, and `Admin` scopes: `list_users`, `create_user`, `update_user_permissions`, `create_invite`, `revoke_sessions`, `delete_user`, `get_remote_access_status`, `run_reachability_test`, `get_bandwidth_usage`, `update_remote_policy`, `get_settings`, `update_settings` (with MCP security immutability), `create_backup`, `list_backups`, `restart_server`, and prompt `setup_remote_access` (expanding admin scope to 42 tools).
  - OAuth 2.1 authorization code flow with PKCE (RFC 7636, S256) and Dynamic Client Registration for MCP clients (`/.well-known/oauth-authorization-server`, `/oauth/register`, `/oauth/authorize`, `/oauth/token`, `/oauth/revoke`).

## [0.4.0] - 2026-10-26

### Added
- M5 Pi 5 excellence + TV client:
  - Thermal and power monitoring (`mbl-platform::thermal`) reading SoC temperature and Raspberry Pi throttling/under-voltage bitmasks, automatically pausing idle jobs above 75 °C and exposing status via `/api/v1/system/health`, MCP `get_health`, and the web Hardware dashboard.
  - Platform profile defaults (`PlatformProfile::defaults`) with tuned concurrency, transcode limits, and cache sizes.
  - Automatic `tmpfs` transcode directory selection (`/run/mbl/transcode` capped at 25% of RAM) on Linux hosts with >= 4 GiB of RAM.
  - Pre-transcoded optimized versions (`mbl-analysis::optimize`, `POST /api/v1/items/{id}/optimize`, `create_optimized_versions` MCP tool) with night-window job execution; `PlaybackService` automatically prefers optimized versions for DirectPlay when the primary version requires transcoding.
  - Trickplay scrub thumbnails (`mbl-analysis::trickplay`): keyframe-only extraction into 320px 10x10 JPEG sprite sheets (`sprite_000.jpg`) with manifest index (`/api/v1/stream/trickplay/{partId}/index.json`).
  - Audio intro detection (`mbl-analysis::intro`): Chromaprint sub-fingerprinting across episodes in a season, chapter name preference, and credits detection (`mbl-analysis::credits`) using silence and black frame heuristics, merged directly into `PlaybackResponse.markers`.
  - `mbl-tv` 10-foot TV client (`crates/mbl-tv`): Slint UI using `mbl-ui-kit` tokens, `linuxkms` for DRM/KMS on Raspberry Pi and `winit` on desktop, embedded `libmpv` with `hwdec=auto-safe`, 2D spatial focus navigation, on-screen keyboard, HDMI-CEC (`libcec`), gamepad (`gilrs`), refresh-rate matching (23.976/24/50/59.94/60 Hz), HDR passthrough, audio passthrough (IEC958), and 6-digit Quick-Connect login flow (`/api/v1/auth/quick-connect`, `/authorize`, `/poll`).
  - Raspberry Pi OS appliance image build stage (`packaging/pi-gen/stage-mbl/`) with TCP BBR + `fq`, volatile journald, log2ram, and optional auto-boot into `mbl-tv`, plus Debian APT repository generation scripts (`packaging/apt/`).
  - Hailo-8 / Hailo-10H NPU multimodal media intelligence (`mbl-hailo`): 64-dimensional L2-normalized scene embeddings, natural-language semantic scene search (`GET /api/v1/ai/search-scenes`, MCP `search_scenes`), visual scene/face tagging, hardware benchmarking (`GET /api/v1/ai/benchmark`), and spoiler-free recaps (`GET /api/v1/ai/recap/{id}`, MCP `get_spoiler_free_recap`) powered by `hailo-ollama` with deterministic fallback.

## [0.3.0] - 2026-10-25

### Added
- M4 Hardware acceleration (`mbl-hwaccel`): platform fingerprinting across Linux (DRM/V4L2/Hailo/Jetson/Raspberry Pi) and Windows (DXGI), FFmpeg capability probing (`-hwaccels`, `-encoders`, `-decoders`, `-filters`), and functional self-testing cached in `hw_capabilities` (`0003_hw_capabilities.sql`).
- Hardware transcode backends in `mbl-transcode` for VAAPI, Intel QSV, NVIDIA NVENC, Raspberry Pi (`V4l2m2m` for Pi 4 and `PiDrmDecode` for Pi 5), and Windows (`D3d11Amf`), plus ordered fallback chains with 5-second early-exit failure detection and 1-hour bad-backend tracking.
- HDR10/HLG-to-SDR BT.709 tone mapping (`tonemap_vaapi`, `vpp_qsv`, `tonemap_cuda`, and software `zscale` + `tonemap=hable`), GPU multi-rendition ABR ladders (`split=N`), and remote HEVC/AV1 output preference on constrained networks.
- Hardware capacity model (`GET /api/v1/system/hw`, `POST /api/v1/system/hw/retest`, `GET /api/v1/system/transcode-capacity`), Admin Hardware & NPU UI (`web/src/pages/admin/Hardware.tsx`), and MCP hardware tools (`get_hw_report`, `get_transcode_capacity`, `run_hw_selftest`) plus `mbl://hw/report` resource.
- Hailo-8 / Hailo-10H NPU detection and cooperative multi-process `VDevice` sharing (`hailo.mode`, `hailo.vdevice_group_id`) for co-tenant setups (such as Frigate, `hailo-ollama`, or GStreamer pipelines), plus `.github/workflows/ffmpeg.yml` custom FFmpeg build pipeline.

### Fixed
- Retry temporary Windows file-sharing and locking failures when deleting expired transcode sessions after FFmpeg exits.
- Include the server executable in Linux Debian packages and verify its presence during release builds.

## [0.2.0] - 2026-10-25

### Added
- M3 Modern UI v1: generated design tokens, four themes with user accents, reusable UI components, responsive desktop/mobile/TV navigation, and an updated home experience.
- Refreshed media details and player with playback prediction, quality and subtitle controls, night mode, playback statistics, and Up Next.
- Command palette, profile picker, English translations with Swedish and German scaffolds, and initial bundle-size budget enforcement.

### Fixed
- Normalize HLS output paths on Windows and make filesystem-path tests platform-independent.

### Changed
- Install FFmpeg in Linux, ARM64, and Windows CI test jobs.

## [0.1.0] - 2026-10-25

### Added
- Cargo workspace, tooling (`just`, CI) and crate skeletons.
- `mbl-server` boots with `/health` and `/api/v1/system/info`, layered configuration, and logging to stdout and a file.
- SQLite database with the initial schema, separate read and write pools, and a backup before migrations.
- `cargo xtask gen-media` synthetic test library generator.
- Built-in device capability profiles (`chrome`, `firefox`, `safari`, `edge`, `generic-hls`) with dynamic client profile merging (`mbl-playback`).
- Pure playback decision engine (`decide`) choosing direct play, direct stream (remux), audio-only transcode or video transcode with human-readable reasons.
- Direct-play streaming endpoint (`GET/HEAD /api/v1/stream/direct/{partId}`) with HTTP `Range` support (`206`/`416`), 6-hour HMAC `?token=` authentication, and library-root path traversal protection.
- Typed FFmpeg pipeline model and pure argument builder (`mbl-transcode`) supporting remux copy, AAC/AC3/Opus audio transcoding, software video encoding (`libx264`/`libx265`/`libsvtav1`), deinterlacing (`yadif`), text/bitmap subtitle burn-in, filter-graph escaping, and fMP4 HLS segment output.
- HLS transcode/remux session manager (`mbl-transcode`, `mbl-stream`) with upfront master/media playlist generation, `/api/v1/stream/hls/{session}/...` endpoints, seek-on-demand FFmpeg restarts, `SIGSTOP`/`SIGCONT` ahead-throttling, 60-second inactivity cleanup, disk quota enforcement, and session concurrency caps.
- External sidecar subtitle detection during library scan (`Movie.en.srt`, `.en.forced.srt`, `.eng.sdh.srt`) and subtitle streaming endpoint (`GET /api/v1/stream/subtitles/{partId}/{streamIndex}.{vtt,ass}`) with FFmpeg WebVTT conversion, raw ASS delivery, and disk caching.
- Playback session negotiation and watch state API (`POST /api/v1/playback`, `/api/v1/playback/{session}/progress`, `/api/v1/playback/{session}/stop`, and cascading `POST/DELETE /api/v1/items/{id}/watched`), resume offset persistence, `watch_history` recording, and automatic pausing of idle background jobs during active playback.
- Model Context Protocol (`mbl-mcp`) server bootstrap mounted at `/mcp` (Streamable HTTP) with `Origin` and WAN validation (`mcp.enabled`, `mcp.allow_wan`, `mcp.allowed_origins`), `mbl-cli mcp --server <url>` stdio proxy, and `just mcp-inspect`.
- Scoped API tokens (`POST/GET/DELETE /api/v1/auth/tokens`; scopes `read`, `playback`, `library`, `users`, `remote`, `livetv`, `admin`; optional expiry and allowed networks), per-caller MCP tool filtering, per-token rate limits, and an `mcp_audit` log with secret redaction and 90-day retention.
- Model Context Protocol tools v0 (21 tools across `system`, `libraries`, `media`, `watch`, `playback`, and `jobs`), static and templated resources (`mbl://server/info`, `mbl://server/health`, `mbl://sessions/active`, `mbl://items/{id}`, `mbl://jobs/{id}`), untrusted metadata hygiene (control/bidi character stripping, structuredContent isolation), and cursor pagination.
- MCP administration REST endpoints (`GET /api/v1/mcp/audit` with token/tool/outcome filters, `GET/PATCH /api/v1/mcp/status` with global kill-switch toggle, `POST /api/v1/mcp/snippets` generating VS Code/Claude Desktop/Cursor/stdio configuration, `GET /api/v1/mcp/presets` for the Token Wizard, and `GET /api/v1/auth/tokens?all=true` for admin token auditing).
- Web client bootstrap (`web/` workspace using Vite, SolidJS, `@solidjs/router`, `@tanstack/solid-query`, `@tanstack/solid-virtual`, `openapi-fetch`, `hls.js`, `@kobalte/core`, Biome, Vitest, typed API client generated via `pnpm gen:api`, auth guard, layout shell, dark theme, and `web-check` in `just check`).
- AI agent administration page (`web/src/pages/admin/AiAgents.tsx`) with Token Wizard, scope presets, one-time secret modal, copy-paste config snippets (VS Code, Claude Desktop, Cursor, stdio), active token revocation table, MCP audit log table with tool/outcome/token filters, and global MCP kill-switch toggle.
- Web MVP screens (`web/`): 4-step setup wizard, full-featured media player with dynamic `DeviceProfile` detection, direct play and HLS (`hls.js`), VTT subtitle switcher and progress reporting; home dashboard with horizontal hub rows (`Continue Watching`, `Up Next`, `Recently Added`); virtualized library poster grid with sort and unwatched filter; detail view with backdrop hero and episodes list; debounced instant search; and user administration.
- Packaging v0.1: Embedded production SPA client via `rust-embed` with SPA routing fallback; Linux Debian package configuration (`cargo-deb`) for amd64 and aarch64 (Raspberry Pi 5) with hardened systemd service unit, `postinst`/`prerm` lifecycle scripts and user/group setup; Windows distribution package structure with `README.txt` and FFmpeg setup instructions; and GitHub Actions release automation (`.github/workflows/release.yml`) building multi-platform release artifacts, checksums (`SHA256SUMS`), and draft GitHub releases on tags `v*`.

