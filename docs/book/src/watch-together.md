# Watch together

Several people on different devices can watch the same title in step, like Jellyfin's
SyncPlay. Each person uses their own player: a browser, the TV mode or a phone.

## Starting a group

1. Open a film or a series and press **Watch together**. For a series the group starts at the
   episode **Play** would start.
2. Your player opens and waits until everyone in the group is ready.
3. Others open **Watch together** in the menu (`/together`) and press **Join** on your group.

The bar at the top of the player shows the group, its members and their state: ready,
buffering, or catching up.

## What follows the group

- **Play, pause and jumps** by any member apply to everyone (or only the host's, when the
  host has turned on *Only the host controls playback*).
- **Buffering:** when someone's player has to wait for data, the group pauses until they
  are ready again. Someone who is still not ready after 15 seconds is marked *catching up*
  and the others go on.
- **Drift:** players that fall behind or run ahead by a little play 5 % faster or slower
  until they are in step; more than a second off and they jump. When the place they jump
  to is not loaded yet and the video is being converted, they jump as far ahead as such a
  jump usually takes on the server (`seekRestartMs`, at most 10 s), so they land in step
  instead of that far behind.
- **Next title:** when a title ends the group moves on to the next one in its queue.
- **Speed** stays at 1× in a group.

## Who may join

A group is visible to the people who can see its current title: their libraries and age
limit decide. If the host moves the group to a title someone may not watch, that person
leaves the group with a message.

Groups live in the server's memory: they end when the last member leaves, after 12 hours
without anyone, or when MBL restarts.

## For developers

- `GET/POST /api/v1/syncplay/groups`, `GET/DELETE /api/v1/syncplay/groups/{id}`,
  `POST …/join`, `POST …/leave`, `PUT …/queue`, `PUT …/settings`.
- `GET /api/v1/syncplay/groups/{id}/socket?memberId=…` is the member's WebSocket. The
  client sends `ping`, `ready`, `buffering`, `play`, `pause`, `seek` and `ended`; the server
  answers `pong` (for clock sync) and sends the group's `state` with the position at a server
  time. A browser passes its token as the subprotocol `bearer.<token>` next to `mbl.v1`.
