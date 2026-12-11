# Home Assistant

MBL talks to Home Assistant over MQTT. Turn it on in **Administration → Server settings →
Integrations → Home Assistant & MQTT**: the broker address (`mqtt://192.168.1.10:1883`), user,
password and topic prefix (`mbl` by default). Home Assistant's MQTT integration must use the
same broker; discovery is on there by default. TLS to the broker is not supported (use the LAN
or Tailscale).

## What appears

- **MBL Media Server**: *Server Status* and *Active Playback Sessions*.
- **One device per player** (a browser tab with MBL, the TV mode, a Cast session, an app):

| Entity | Kind | When |
|---|---|---|
| State | sensor (`playing`, `paused`, `idle`) | always |
| Now playing | sensor, e.g. `Dark Matter – S2E9 – How to Build the Box`; attributes `series`, `season`, `episode`, `media_type`, `item_id`, `position_s`, `duration_s`, `progress`, `volume` | always |
| Position, Duration, Progress | sensors (seconds, %) | always |
| Play, Pause, Stop | buttons | Play/Pause when the player has a command connection |
| Next episode, Previous episode | buttons | with a command connection |
| Volume | number 0–100 % | with a command connection |
| Go to position | number in seconds | with a command connection |

A player with a command connection is one that MBL can steer: the web app (also the TV mode)
and MBL's own clients. A playback in an app that only reports its progress (a Jellyfin app, for
example) appears as *Playback on …* with the sensors and **Stop** only.

Home Assistant shows a player as unavailable when MBL is not connected to the broker or the
player is gone; after 10 minutes a gone player is removed.

There is no Home Assistant `media_player` entity: Home Assistant's MQTT integration has no such
type. Use the entities above in dashboards and automations.

## Commands

Each player listens on `<prefix>/player/<id>/command` (the id is in the device's MQTT info).
Besides the buttons, automations can publish:

| Payload | Does |
|---|---|
| `PLAY`, `PAUSE`, `PLAY_PAUSE`, `STOP` | as named |
| `SEEK 125` | go to 125 s |
| `VOLUME 30` | volume 30 % |
| `NEXT`, `PREVIOUS` | the next or previous episode of the show that plays |
| `PLAY_ITEM 979` or `PLAY_ITEM 979 60` | start title 979 (from its address in MBL, `/item/979`), optionally at 60 s |

JSON works too: `{"action": "play_item", "item_id": 979, "start": 60}`. `PLAY_ITEM`, `NEXT`
and `PREVIOUS` only start titles the player's owner may watch (libraries and age limit).

## Topics

| Topic | Content |
|---|---|
| `<prefix>/status` | `online` / `offline` (retained; last will) |
| `<prefix>/player/<id>/state` | `playing`, `paused`, `idle` |
| `<prefix>/player/<id>/attributes` | JSON as in the table above |
| `<prefix>/player/<id>/availability` | `online` / `offline` (retained) |
| `homeassistant/device/<prefix>_<id>/config` | device discovery (retained) |
