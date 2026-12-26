# Security

## Report a problem privately

Please do not open a public issue for a security problem.

Use GitHub's private report instead: **[Report a vulnerability](https://github.com/msorenss/mbl/security/advisories/new)**
(the **Security** tab). Only you and the maintainer can read it.

Tell us, as far as you can:

- the version of MBL, and how it is installed (package, Windows installer, Docker);
- what someone could do, and what they need first (an account, the same network, nothing at all);
- the steps to see it.

Leave out passwords, tokens and private addresses. MBL's log can hold search words, addresses and your public
IP, so read it before you attach it.

MBL is looked after by one person in their spare time, so an answer can take some days. We tell you when we have
read the report, what we find, and when a fix is out, and name you in the release notes if you like. There is no
reward programme.

## Which versions get fixes

The newest release. Fixes come in a new release, not as patches for older ones. See
[the latest release](https://github.com/msorenss/mbl/releases/latest).

## Reaching MBL from outside

MBL is made for the home network. For access from outside we recommend Tailscale rather than an open port:
[Remote access](docs/book/src/remote-access.md).

## More

- [Threat model](docs/threat-model.md): what MBL protects, and against what.
- [The latest review](docs/audits/2026-12-10-security-audit.md), made by the project itself with AI tools. It is not
  an independent audit.
