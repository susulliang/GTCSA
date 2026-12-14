# GTCSA lobby protocol

Wire contract between the Rust client (`crates/GTCSA/src/net_client.rs`,
shared types in `crates/engine_core/src/net_protocol.rs`) and this Worker.

## Versions

| Version | Status | Adds |
| --- | --- | --- |
| 1 | supported (legacy) | 4-digit lobby, `state` / `fire` / `hit` / `respawn`, character select |
| 2 | current | `protocol`, room `mode`, `mode_state` channel, per-mode capacity |

The Worker speaks v1..v2. Clients send `v=2`; omitting `v` means v1.
A v2 client talking to an old v1 Worker simply receives no `protocol`/`mode`
fields and falls back to the legacy deathmatch lobby. A v1 client joining a v2
Worker is accepted but never sees mode data.

## Connection

```
GET /ws?lobby=1234&name=Player&char=sul&v=2&mode=GUNRACE
```

- `lobby`: exactly 4 digits.
- `name`: 1..20 chars (client-side sanitised to `[A-Za-z0-9_-]`).
- `char`: `sul` | `botty` | `ninja`.
- `v`: `1` or `2`; anything else is HTTP 400.
- `mode`: `DEATHMATCH` | `GUNRACE` | `COOP_SIEGE`, only honoured for v2.
  The first member creates the room mode; it is immutable until the room is empty.

| Mode | Team shape | Players | Notes |
| --- | --- | --- | --- |
| `DEATHMATCH` | FFA | 1-8 | legacy default, kept for v1 compatibility |
| `GUNRACE` | FFA | 2-8 | v0.2 target, weapon tier / kill progress |
| `COOP_SIEGE` | PvE coop | 2-4 | v0.2 target, shared core HP / waves / downed rescue |

Rejections happen before the WebSocket upgrade: HTTP 400 for invalid
parameters, HTTP 409 for a mode conflict or a full room. The room mode is
released once the last socket leaves, so a code can be reused for another mode.

## `welcome` (server -> client, protocol 2)

```json
{
  "type": "welcome",
  "protocol": 2,
  "id": 3,
  "lobby": "1234",
  "name": "Player",
  "character": "sul",
  "mode": {
    "id": "GUNRACE",
    "label": "GUN RACE",
    "team_mode": "ffa",
    "pve": false,
    "min_players": 2,
    "max_players": 8,
    "player_count": 3
  },
  "mode_state": {
    "seq": 7,
    "mode": "GUNRACE",
    "source": 1,
    "source_name": "Alpha",
    "ts": 1767000000000,
    "data": { "gunrace": { "players": { "1": { "tier": 2, "kills": 5 } } } }
  },
  "peers": [{ "id": 1, "name": "Alpha", "character": "sul", "state": null }]
}
```

`mode_state` is the latest persisted snapshot or `null`. Protocol-1 welcomes
contain neither `mode` nor `mode_state`.

## `mode_state` (client -> server -> all v2 peers)

```json
{ "type": "mode_state", "mode": "GUNRACE", "data": { "gunrace": { "players": {} } } }
```

- `data` must be a JSON object of at most 4096 bytes.
- The Worker validates `mode` against the room mode, assigns a monotonic
  `seq`, stamps `source`/`source_name`/`ts`, persists the snapshot per room and
  broadcasts the same frame to every protocol-2 peer, including the sender.
  This is a full-snapshot, last-writer-wins channel: the Worker never merges
  or simulates. Clients that see a lower `seq` must ignore it.
- Late joiners receive the current snapshot in `welcome`.
- Snapshots are cleared when the room becomes empty.
- There is no server authority. Gameplay (in `crates/GTCSA`) owns the rules and
  decides what to publish.

Payload namespaces currently understood by the client types:

```jsonc
// GUNRACE: weapon tier + kill progress per network id
{ "gunrace": { "players": { "1": { "tier": 2, "kills": 5, "finished": false } } } }

// COOP_SIEGE: shared core, wave progress, downed players
{ "coop_siege": {
  "core_hp": 850, "core_hp_max": 1000, "wave": 3, "wave_total": 5,
  "phase": "combat",
  "downed": [{ "id": 2, "bleed_out": 18.5, "rescue_progress": 0.4 }]
} }
```

Unknown namespaces are preserved as opaque JSON so gameplay can evolve the
payload without breaking older clients.

## Errors

HTTP before upgrade: `400` invalid query, `409` mode conflict / room full.

WebSocket `error` frames are non-fatal and only sent to the offending socket:

| `code` | Cause |
| --- | --- |
| `protocol_too_old` | v1 socket sent `mode_state` |
| `mode_mismatch` | payload `mode` differs from the room mode |
| `mode_state_invalid` | `data` is not a JSON object |
| `mode_state_too_large` | serialised `data` exceeds 4096 bytes |

## Endpoints

- `GET /health` -> `{ ok, service, protocol }`
- `GET /lobby/:code` -> current mode descriptor, `mode_state`, roster size
- `GET /ws?...` -> WebSocket upgrade

## Integration points

- `engine_core::{GameMode, ModeConfig, ModeStateData, GunRaceState, CoopSiegeState, ModeStateSnapshot}`
- `NetClient::send_mode_state(&ModeStateData)`
- `NetInbound::ModeState { snapshot }`
- Lobby UI: `F4` GUNRACE, `F5` COOP_SIEGE, `F6` DEATHMATCH.

## Local verification

```bash
cd workers/gtcsa-sfu
npm install
npm run check        # tsc --noEmit
npm run dev          # http://127.0.0.1:8787
curl http://127.0.0.1:8787/lobby/1234
```

`npm run deploy` publishes to the `gtcsa-sfu` Worker. No Durable Object class
or migration tag was added in v0.2, so the existing `v1` SQLite migration
remains valid.
