# GTCSA lobby protocol

Wire contract between the Rust client (`crates/GTCSA/src/net_client.rs`,
shared types in `crates/engine_core/src/net_protocol.rs`) and this Worker.

## Versions

| Version | Status | Adds |
| --- | --- | --- |
| 1 | supported (legacy) | 4-digit lobby, `state` / `fire` / `hit` / `respawn`, character select |
| 2 | supported | `protocol`, room `mode`, `mode_state` channel, per-mode capacity |
| 3 | current | `RAID` room (1-4 co-op), server-anchored 25 min raid clock, `raid_state` channel, extraction points / signal smoke / drops, durable stash vault |

The Worker speaks v1..v3. Clients send `v=3`; omitting `v` means v1.

Compatibility rules:

- v1 clients (no `v`) keep connecting to the legacy deathmatch lobby and never
  see mode or raid data.
- v2 clients keep the whole v2 surface: `welcome.mode`, `mode_state`, per-mode
  capacity. They never receive `raid_state`, `stash` or vault frames.
- `mode=RAID` requires `v=3`; a v2 client asking for it gets HTTP 400, and a
  v2 client joining an existing RAID room gets HTTP 409. Nothing changes for
  the v0.2 `GUNRACE` / `COOP_SIEGE` rooms.
- v3 clients talking to a v2 Worker simply get no `raid_session`, `raid_state`
  or `stash`; the client treats them as `None` and stays in v2 mode.

## Connection

```
GET /ws?lobby=1234&name=Player&char=sul&v=3&mode=RAID&pid=Player
```

- `lobby`: exactly 4 digits.
- `name`: 1..20 chars (client-side sanitised to `[A-Za-z0-9_-]`).
- `char`: `sul` | `botty` | `ninja` | `swat` | `scifi` | `punk`.
- `v`: `1`, `2` or `3`; anything else is HTTP 400.
- `mode`: `DEATHMATCH` | `GUNRACE` | `COOP_SIEGE` | `RAID`.
  The first member creates the room mode; it is immutable until the room is
  empty. `RAID` is protocol-3 only.
- `pid` (v3 only): 1..32 chars of `[A-Za-z0-9_-]`, defaults to `name`. It is
  the durable stash key, so rejoining with the same value loads the same
  credits, items and equipped loadout.

| Mode | Team shape | Players | Protocol | Notes |
| --- | --- | --- | --- | --- |
| `DEATHMATCH` | FFA | 1-8 | 1+ | legacy default, kept for v1 compatibility |
| `GUNRACE` | FFA | 2-8 | 2+ | v0.2, weapon tier / kill progress |
| `COOP_SIEGE` | PvE coop | 2-4 | 2+ | v0.2, shared core HP / waves / downed rescue |
| `RAID` | PvE coop | 1-4 | 3 | v0.2.1 extraction raid: 25 min clock, 3 extraction points, death drops, stash payout |

Rejections happen before the WebSocket upgrade: HTTP 400 for invalid
parameters, HTTP 409 for a mode conflict, a protocol mismatch or a full room.
The room mode and the raid session are released once the last socket leaves,
so a code can be reused for another mode. Stashes live in a separate vault and
are never cleared with the room.

## `welcome` (server -> client, protocol 3)

```json
{
  "type": "welcome",
  "protocol": 3,
  "id": 3,
  "lobby": "1234",
  "name": "Player",
  "character": "sul",
  "pid": "Player",
  "server_time": 1767000000000,
  "mode": {
    "id": "RAID",
    "label": "RAID",
    "team_mode": "coop",
    "pve": true,
    "min_players": 1,
    "max_players": 4,
    "player_count": 2
  },
  "peers": [{ "id": 1, "name": "Alpha", "character": "sul", "state": null }],
  "raid_session": {
    "raid_id": "0b0f...",
    "started_at": 1766999100000,
    "ends_at": 1767000600000,
    "duration_secs": 1500,
    "created_at": 1766999100000,
    "server_time": 1767000000000,
    "time_left_secs": 600
  },
  "raid_state": {
    "seq": 9,
    "source": 1,
    "source_name": "Alpha",
    "ts": 1767000000000,
    "data": {
      "time_left": 600.0,
      "phase": "live",
      "extractions": [
        {
          "id": "MID_LEVELS_HELIPAD",
          "label": "MID-LEVELS HELIPAD",
          "state": "open",
          "countdown": 45.0,
          "signal_smoke": true,
          "smoke_color": "green"
        }
      ],
      "drops": [
        {
          "id": 4,
          "owner_id": 2,
          "owner_name": "Bravo",
          "pos": [1.0, 2.0, 3.0],
          "credits": 250,
          "items": [{ "id": "smg_mp5", "name": "MP5", "qty": 1, "value": 300 }],
          "claimed_by": null
        }
      ]
    }
  },
  "stash": {
    "player_id": "Player",
    "credits": 1200,
    "revision": 3,
    "items": [{ "id": "rifle_ak", "name": "AK", "qty": 1, "value": 900 }],
    "equipped": ["rifle_ak"],
    "updated_at": 1767000000000
  },
  "mode_state": {
    "seq": 7,
    "mode": "RAID",
    "source": 1,
    "source_name": "Alpha",
    "ts": 1767000000000,
    "data": {}
  }
}
```

- `mode`, `mode_state`: as in protocol 2 (absent for v1 welcomes).
- `raid_session` / `raid_state` / `stash`: v3 only, `null` when not applicable.
  `raid_state` is the latest persisted snapshot; late joiners use it plus
  `raid_session.ends_at - server_time` to line up the shared countdown.
- `server_time` is unix milliseconds and may be used to correct client clock
  skew for the raid timer.

## Raid clock

When the first peer creates a `RAID` room the Worker starts a session:

- `duration_secs = 1500` (25 minutes), `started_at` / `ends_at` in unix ms.
- The session is persisted per room and cleared when the room empties.
- The Worker does not run the raid simulation. It only owns the wall clock;
  gameplay reads `RaidSessionNet::time_left_secs(server_time)` and publishes the
  authoritative `raid_state.time_left`.

## `mode_state` (v2, unchanged)

```json
{ "type": "mode_state", "mode": "GUNRACE", "data": { "gunrace": { "players": {} } } }
```

- `data` must be a JSON object of at most 4096 bytes.
- The Worker validates `mode` against the room mode, assigns a monotonic
  `seq`, stamps `source`/`source_name`/`ts`, persists the snapshot per room and
  broadcasts the same frame to every protocol-2+ peer, including the sender.
- Full-snapshot, last-writer-wins: the Worker never merges or simulates.
  Clients that see a lower `seq` must ignore it.
- There is no server authority. Gameplay (in `crates/GTCSA`) owns the rules.

## `raid_state` (client -> server -> all v3 peers)

```json
{
  "type": "raid_state",
  "data": {
    "time_left": 1487.5,
    "phase": "live",
    "extractions": [
      { "id": "STAR_FERRY_PIER_TUNNEL", "state": "closing", "countdown": 12.0, "signal_smoke": true }
    ],
    "drops": [
      {
        "id": 4,
        "owner_id": 2,
        "owner_name": "Bravo",
        "pos": [12.0, 0.0, -8.5],
        "credits": 250,
        "items": [{ "id": "smg_mp5", "qty": 1, "value": 300 }],
        "claimed_by": null
      }
    ]
  }
}
```

Validation performed by the Worker:

- Only accepted in a `RAID` room from a protocol-3 socket.
- `data` must be a JSON object of at most 8192 bytes.
- `time_left`: seconds, `0..86400`. `phase`: `preparing` | `live` |
  `extracted` | `failed` (lowercased).
- `extractions`: at most the three canonical points. `id` must be one of
  `MID_LEVELS_HELIPAD`, `STAR_FERRY_PIER_TUNNEL`, `MTR_EMERGENCY_EXIT`; the
  server overwrites `label` from its registry so clients cannot spoof names.
  `state` is `locked` | `open` | `closing` | `closed`; `countdown` is seconds
  `0..86400`; `signal_smoke` is a boolean; `smoke_color` is a short label.
- `drops`: at most 16 entries. Each needs `pos: [x, y, z]` numbers plus
  numeric `id` / `owner_id` / `credits` and sanitised `items`. `claimed_by` is
  `null` or a network id. A drop stays recoverable while `claimed_by` is null;
  a teammate recovers it by publishing the same snapshot with `claimed_by` set
  to their id.
- Unknown top-level keys and unknown fields on known objects are preserved, so
  gameplay can extend the payload without a protocol bump.

The Worker assigns a monotonic per-room `seq`, stamps `source`, `source_name`
and `ts`, persists the snapshot (so late joiners get it in `welcome`) and
broadcasts it to every protocol-3 peer including the sender. Clients keep the
newest `seq`. Snapshots are cleared when the room empties.

## Stash vault (v3)

Stash and equipment persistence lives in a second Durable Object,
`PlayerVault`, one instance per `pid`, backed by the SQLite storage engine
(`wrangler.toml` migration `v2`). The lobby Worker proxies reads and writes;
the Rust client never talks to the vault directly.

### `stash` frames (server -> client)

Emitted on join (`welcome.stash`), after `stash_load`, after a successful
`stash_save`, after an extraction payout, and on conflicts:

```json
{ "type": "stash", "player_id": "Player", "credits": 1200, "revision": 3,
  "items": [], "equipped": ["rifle_ak"], "updated_at": 1767000000000 }
```

A stale save produces:

```json
{ "type": "stash_conflict", "player_id": "Player", "credits": 1200,
  "revision": 4, "items": [], "equipped": [] }
```

### `stash_load` / `stash_save` (client -> server)

```json
{ "type": "stash_load" }
```

```json
{ "type": "stash_save", "revision": 3, "credits": 1200,
  "items": [{ "id": "rifle_ak", "name": "AK", "qty": 1, "value": 900 }],
  "equipped": ["rifle_ak"] }
```

- `revision` is optimistic concurrency: it must equal the revision last
  received from the Worker. On success the Worker bumps it and replies with the
  new `stash`; on mismatch it replies `stash_conflict` with the newer server
  copy and changes nothing.
- Limits: credits `0..1e9`, at most 128 stash items (id 64 chars, qty 1..1e6,
  value 0..1e9), at most 16 equipped ids.

### `raid_extract` (client -> server)

```json
{ "type": "raid_extract", "extraction": "MID_LEVELS_HELIPAD",
  "request_id": "3-MID_LEVELS_HELIPAD-12", "credits": 1200,
  "items": [{ "id": "smg_mp5", "name": "MP5", "qty": 1, "value": 300 }] }
```

- Only in a `RAID` room from a protocol-3 socket with a bound `pid`.
- `extraction` must be one of the three canonical ids.
- The vault atomically adds `credits` (clamped to `1e9`) and merges `items`
  by id into the stash, bumps `revision`, and appends to `extract_log`.
- `request_id` makes payout idempotent: replaying the same id returns the
  current stash with `duplicate: true` instead of paying out twice.
- The sender receives a `stash` frame (with `extraction`); teammates receive
  `peer_extracted`:

```json
{ "type": "peer_extracted", "id": 2, "name": "Bravo",
  "extraction": "MID_LEVELS_HELIPAD", "credits": 2400, "duplicate": false }
```

`credits` in `peer_extracted` is the teammate's total stash balance after the
deposit, not the payout amount.

## Errors

HTTP before upgrade: `400` invalid query, `409` mode conflict / room full /
protocol mismatch.

WebSocket `error` frames are non-fatal and only sent to the offending socket:

| `code` | Cause |
| --- | --- |
| `protocol_too_old` | v1 socket sent `mode_state`, or a v<3 socket sent a raid/stash frame |
| `mode_unset` | `mode_state` before the room has a mode |
| `mode_mismatch` | `mode_state` payload `mode` differs from the room mode, or a raid frame outside a `RAID` room |
| `mode_state_invalid` | `data` is not a JSON object |
| `mode_state_too_large` | serialised `data` exceeds 4096 bytes |
| `raid_state_invalid` | raid payload failed validation (unknown extraction id/state, malformed drop, ...) |
| `raid_state_too_large` | serialised raid `data` exceeds 8192 bytes |
| `no_profile` | stash/raid frame from a socket without a bound `pid` |
| `stash_invalid` | `stash_save.revision` is not a non-negative integer |
| `extract_invalid` | unknown `raid_extract.extraction` |
| `vault_unavailable` | the `PlayerVault` Durable Object could not be reached |

## Endpoints

- `GET /health` -> `{ ok, service, protocol: 3 }`
- `GET /lobby/:code` -> mode descriptor, `mode_state`, `raid_session`,
  `raid_state`, roster size
- `GET /vault/:pid` -> durable stash record for that profile (debug helper)
- `GET /ws?...` -> WebSocket upgrade

## Integration points

- `engine_core::{RoomMode, RaidSessionNet, RaidStateSnapshot, RaidNetState,
  ExtractionPointNet, ExtractionState, RaidDropNet, StashNet, StashItemNet,
  RAID_MODE_ID, RAID_DURATION_SECS, RAID_EXTRACTIONS}`
- `NetClient::connect_raid(...)` / `NetClient::connect_room(..., RoomMode::Raid)`
- `NetClient::send_raid_state(&RaidNetState)`
- `NetClient::send_extract(extraction, credits, &items) -> request_id`
- `NetClient::send_stash_load()` / `NetClient::send_stash_save(&StashNet)`
- `NetInbound::{RaidState, Stash, StashConflict, PeerExtracted}` and the raid
  fields on `NetInbound::Connected`
- Lobby UI: `F7` selects `RAID`; `F4`/`F5`/`F6` keep `GUNRACE` /
  `COOP_SIEGE` / `DEATHMATCH`.

Gameplay rules (which point opens when, smoke color, drop contents, raid
success/failure) are implemented in `crates/GTCSA`, not in this Worker.

## Local verification

```bash
cd workers/gtcsa-sfu
npm install
npm run check        # tsc --noEmit
npm run dev          # http://127.0.0.1:8787
curl http://127.0.0.1:8787/health
curl http://127.0.0.1:8787/lobby/1234
curl http://127.0.0.1:8787/vault/Player
npx wrangler deploy --dry-run
```

`npm run deploy` publishes to the `gtcsa-sfu` Worker. v0.2.1 adds the
`PlayerVault` SQLite Durable Object with migration tag `v2`; the existing `v1`
`LobbyRoom` migration is unchanged and both are additive.
