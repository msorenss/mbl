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

- **Two-factor authentication** (TOTP) is set up under **Account**. The login
  page says when a code is needed or wrong. An administrator can require it for
  administrators.
- **Sign in a device** (`/connect`, in the user menu) signs in a TV or another
  device that shows a short code, without typing the password there.
- **Account → Delete account** removes your account after you enter your
  password; managed profiles and the last administrator cannot.

## Your settings

Theme, accent, language (23 languages), subtitle style and playback choices
follow your account between devices. **Edit menu** in the user menu reorders
and hides the menu entries (drag, or use the arrows); **Reset** brings back the
default. The start page cannot be hidden.

MBL can be installed as an app from the browser on phones and tablets.
