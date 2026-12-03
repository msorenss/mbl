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
  page says when a code is needed or wrong. Administrators signing in from
  outside the home network must have it. Turning it off needs your password.
- **Account → Password** changes your password; it needs the current one, and
  your other devices are signed out.
- **Sign in a device** (`/connect`, in the user menu) signs in a TV or another
  device that shows a short code, without typing the password there.
- **Account → Delete account** removes your account after you enter your
  password; managed profiles and the last administrator cannot.

## Forgotten passwords and lost phones

On **Users**, an administrator can for another account:

- **Reset password**, either with a **one-time link** (valid 24 hours, shown
  once; send it however you like, and the person chooses a new password at
  `/reset/…`) or with a **temporary password** that the person must change
  right after signing in. Either way the account is signed out everywhere and
  older reset links stop working.
- **Turn off 2FA** for someone who lost their authenticator; they can set it up
  again under **Account**.

MBL does not send email; administrators change their own password under
**Account**.

## Your settings

Theme, accent, language (23 languages), subtitle style and playback choices
follow your account between devices. **Edit menu** in the user menu reorders
and hides the menu entries (drag, or use the arrows); **Reset** brings back the
default. The start page cannot be hidden.

MBL can be installed as an app from the browser on phones and tablets.
