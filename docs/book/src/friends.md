# Friends on other MBL servers

A friend who runs their own MBL can use part of yours without an account and password of
their own on your server. They keep signing in at home and open your server from there.

## Sharing with a friend (on your server)

1. **Administration → Users → Invitations**: choose the libraries and an age limit, then
   **Create invitation**.
2. Send the **Friend link** (`https://your.server/friends/join?code=…`) to your friend. The
   ordinary **Invitation link** next to it is for someone without MBL.
3. Once they have joined, they are listed under **Friends from other servers**. Their account
   is an ordinary user you can give other libraries or an age limit on the Users page.
   **End friendship** removes the account with its history and sessions.

Your server must be reachable from your friend's server and browser: over the internet with
port forwarding or [Tailscale Funnel](remote-access.md#tailscale-funnel), or on a tailnet you
share.

## Joining a friend's server (on your own server)

1. **Account & security → Servers → Friends' servers**: paste the friend link and
   **Join server**. Your server redeems the invitation; the link works once.
2. **Open** opens their server in a new tab, already signed in as you. What you watch there is
   kept there, with their server's rules.
3. **Leave** tells their server you left (your account there goes) and forgets it here.

## How it works

Your friend's server makes a local account for you from the invitation, with a random password
nobody knows, and gives your server a token. Your server keeps the token; your browser never
sees it. **Open** trades the token for a one-time sign-in code (valid for two minutes) and sends
your browser to `/friend-sign-in` on their server, which swaps the code for a normal session.
No library data is copied between the servers. Redeeming invitations is limited like
password sign-in.
