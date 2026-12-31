# Users and profiles

## Accounts and invitations

Administrators manage accounts under **Users**. **Invite** creates a one-time
link with the libraries the new account may see, an optional age limit and how
long the link is valid. Whoever opens `/invite/<code>` chooses a name and
password; the link can only be used once and can be revoked before that.

**Permissions** on a user sets the libraries, whether it is a managed profile,
an age limit and a PIN.

## Profiles and PINs

**Profiles** switches between profiles on a shared device. Managed profiles
(for children) have an age limit; a profile with a PIN asks for
it when you switch to it, also for an ordinary account with a PIN. After five
wrong PINs, at most ten attempts per hour are allowed for that profile.

Age limits apply everywhere: browsing, search, the guide and Live TV, DVR,
the assistant and movie night. (DLNA has no sign-in; it has its own rating limit.)

## Signing in

- **Two-factor authentication** (TOTP) is set up under **Account**: scan the QR
  code with an authenticator app (MBL draws it itself; the secret never goes to
  another service) or type the secret. The login page says when a code is
  needed or wrong. Administrators signing in from outside the home network must
  have it. Turning it off needs your password.
- **Sign-in codes by email** are the alternative for people without an
  authenticator app: with a confirmed email address, turn them on under
  **Account → Email & notices** (it needs your password). After your password, MBL emails
  a six-digit code (valid 10 minutes, once; a new one at most every half
  minute) and the login page asks for it. An authenticator app, if you have
  one, is used instead. Administrators outside the home network still need an
  authenticator app.
- **Account → Sign-in & security → Password** changes your password; it needs the current one, and
  your other devices are signed out.
- **Sign in a device** (`/connect`, in the user menu) signs in a TV or another
  device that shows a short code, without typing the password there.
- **Sign in with another device** on the login page does it the other way round:
  the browser shows a code and a QR code; scan it with a phone that is signed in
  (or type the code on its **Sign in a device** page), approve, and the browser
  signs in by itself. The code works for 10 minutes. A signed-out phone that
  scans it signs in first and then lands on the approval page.
- **Account → Delete account** removes your account after you enter your
  password; managed profiles and the last administrator cannot.

## Forgotten passwords and lost phones

On **Users**, an administrator can for another account:

- **Reset password**, either with a **one-time link** (valid 24 hours, shown
  once; send it however you like, and the person chooses a new password at
  `/reset/…`) or with a **temporary password** that the person must change
  right after signing in. Either way the account is signed out everywhere and
  older reset links stop working.
- **Sign out everywhere** ends every sign-in of the account, for example after a
  lost phone. The password stays the same, and so do the account's API tokens.
- **Turn off 2FA** for someone who lost their authenticator; they can set it up
  again under **Account**.

**Users → Set email** gives someone an address (counted as confirmed). People
set their own under **Account → Email & notices**; a new address gets a six-digit
confirmation code by email, and one address belongs to one account.

### When no administrator can sign in

If the only administrator has lost their authenticator, or the server's
[key file](backups.md#the-key-file) is gone, turn two-factor sign-in off on the
server itself. The password still applies. On Linux:

```bash
sudo -u mbl mbl-server --config /etc/mbl/mbl.toml disable-2fa <username>
```

On Windows, in a terminal opened as administrator, in the folder MBL is installed in:

```powershell
.\mbl-server.exe disable-2fa <username>
```

MBL can keep running meanwhile. Set two-factor sign-in up again under **Account**.

### By email

An administrator sets up email under **Server settings → Email**. For Gmail,
iCloud and Yahoo it takes the address and an app password, which you make in
your account there. Choose **Another mail server** for anything else (SMTP
server, STARTTLS/TLS/none, port, username and password). **Send test** checks
it. **MBL's address in the emails** is where links in them lead: choose one that
works for the people who get them, also away from home.

Then **Forgot password?** on the login page takes a username or a
confirmed email address and emails a one-time link (valid an hour) to choose a
new password. The page answers the same whether or not such an account exists,
and sends at most one link per account every two minutes. Accounts without a
confirmed address still need an administrator. The mail server's password is never shown again after saving.

Administrators change their own password under **Account**.

## Your settings

Theme, accent, language (23 languages), subtitle style and playback choices
follow your account between devices. **Edit menu** at the bottom of the menu
(on a phone under **More**) reorders and hides the menu entries (drag, or use the
arrows), for example with Karaoke first; **Reset to default** brings back the
usual order. Home cannot be hidden. TV mode follows the same order. **Start page**, also under
**Edit menu**, is what MBL opens on, for example Karaoke or WebTV; Home in the menu still goes Home.

Each library also remembers how you sort it: by title, date added, release year,
rating or your own rating, in either direction. The choice is yours alone and
follows your account.

**Account → Servers** switches to another MBL server, or to another address of
this one (home network, Tailscale, the public address), with one click: it lists
this server's addresses, the linked servers you may use and up to 16 servers you
add yourself (a name and an `http(s)://host:port` address). Each address keeps
its own sign-in in the browser, so you sign in once per address and switching
back and forth afterwards needs no new login.

**Account → Email & notices → Notices** lets movie-night invitations and results reach a device
even when MBL is closed (web push). Choose **Turn on for this device** on each
phone or computer and allow notices when the browser asks; **Send a test
notice** checks every device on the list, and **Remove** stops one. This needs
MBL opened over HTTPS (or on `localhost`). On iPhone and iPad, add MBL to the
Home Screen first and turn notices on from there. Notices go through the
browser maker's push service (Google, Mozilla, Apple or Microsoft) encrypted,
so that service cannot read them; the server's push key is made on first use
and kept in its settings.

MBL can be installed as an app from the browser on phones and tablets.
