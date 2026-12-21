use engine_core::{CharacterAppearanceNet, NetVehicleState};
use engine_core::{
    GameMode, GtaNetState, GtaStateSnapshot, ModeConfig, ModeStateData, ModeStateSnapshot,
    PROTOCOL_VERSION, RaidNetState, RaidSessionNet, RaidStateSnapshot, RoomMode, StashItemNet,
    StashNet,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

pub use crate::character_choice::CharacterChoice;

pub const DEFAULT_SFU_URL: &str = "wss://gtcsa-sfu.econote.workers.dev";

#[cfg(test)]
mod character_choice_tests {
    use super::CharacterChoice;

    #[test]
    fn character_choices_round_trip_through_wire_strings() {
        for ch in [
            CharacterChoice::Sul,
            CharacterChoice::Botty,
            CharacterChoice::Ninja,
            CharacterChoice::Swat,
            CharacterChoice::SciFi,
            CharacterChoice::Punk,
            CharacterChoice::Ronan,
        ] {
            assert_eq!(CharacterChoice::from_str(ch.as_str()), ch);
            assert!(!ch.display_name().is_empty());
        }
        assert_eq!(CharacterChoice::from_str("sci-fi"), CharacterChoice::SciFi);
        assert_eq!(CharacterChoice::from_str("unknown"), CharacterChoice::Sul);
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlayerNetState {
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub body_yaw: f32,
    pub crouch_t: f32,
    pub pre_jump_t: f32,
    pub grounded: bool,
    pub aim_blend: f32,
    pub weapon_idx: u8,
    pub hp: f32,
    /// v0.2.3 custom character mirror. Defaults for v0.2.2 peers that omit it.
    #[serde(default)]
    pub appearance: CharacterAppearanceNet,
    /// v0.2.3 driven-vehicle snapshot; omitted entirely while on foot so old
    /// peers keep parsing the frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vehicle: Option<NetVehicleState>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RemotePeerInit {
    pub id: u32,
    pub name: String,
    pub character: String,
    pub state: Option<PlayerNetState>,
}

#[derive(Clone, Debug)]
pub enum NetInbound {
    Connected {
        my_id: u32,
        lobby: String,
        peers: Vec<RemotePeerInit>,
        protocol: u16,
        mode: Option<ModeConfig>,
        mode_state: Option<ModeStateSnapshot>,
        /// Server-anchored raid clock (protocol 3 RAID rooms only).
        raid_session: Option<RaidSessionNet>,
        /// Latest persisted raid snapshot at join time.
        raid_state: Option<RaidStateSnapshot>,
        /// Latest persisted GTA city snapshot at join time (protocol 3 GTA rooms).
        gta_state: Option<GtaStateSnapshot>,
        /// Durable stash loaded from the Worker's SQLite vault.
        stash: Option<StashNet>,
        /// Server clock in unix ms (protocol 3+), for the shared raid countdown.
        server_time: u64,
    },
    PeerJoin {
        id: u32,
        name: String,
        character: CharacterChoice,
        /// v0.2.3 appearance mirror relayed by the Worker.
        appearance: CharacterAppearanceNet,
    },
    PeerLeave {
        id: u32,
    },
    CharSelect {
        id: u32,
        character: CharacterChoice,
        appearance: CharacterAppearanceNet,
    },
    State {
        id: u32,
        name: String,
        character: CharacterChoice,
        state: PlayerNetState,
    },
    Fire {
        id: u32,
        origin: [f32; 3],
        dir: [f32; 3],
        weapon_idx: u8,
    },
    Hit {
        from_id: u32,
        from_name: String,
        target_id: u32,
        damage: f32,
        headshot: bool,
        killed: bool,
    },
    Respawn {
        id: u32,
    },
    /// Latest `mode_state` snapshot from the room (protocol >= 2).
    ModeState {
        snapshot: ModeStateSnapshot,
    },
    /// Latest `raid_state` snapshot: 25 min clock, extraction points, drops.
    RaidState {
        snapshot: RaidStateSnapshot,
    },
    /// Latest `gta_state` snapshot: wallet, wanted heat, contracts, events.
    GtaState {
        snapshot: GtaStateSnapshot,
    },
    /// v0.2.3 driver-seat lock broadcast when a peer claims a vehicle.
    VehicleLock {
        vehicle_id: u32,
        holder: u32,
        name: String,
    },
    /// v0.2.3 reply to this peer's `vehicle_claim`.
    VehicleClaimResult {
        vehicle_id: u32,
        ok: bool,
        holder: Option<u32>,
    },
    /// v0.2.3 driver-seat release (explicit or on disconnect).
    VehicleRelease {
        vehicle_id: u32,
        holder: u32,
    },
    /// Authoritative stash after a load, save or extraction payout.
    Stash {
        stash: StashNet,
    },
    /// Optimistic-concurrency failure: the Worker returned its newer copy.
    StashConflict {
        stash: StashNet,
    },
    /// A teammate extracted and banked loot into their stash.
    #[allow(dead_code)]
    PeerExtracted {
        id: u32,
        name: String,
        extraction: String,
        /// Teammate's stash total after the deposit.
        credits: u64,
        /// True when the Worker deduplicated a retried extraction.
        duplicate: bool,
    },
    /// Non-fatal server notice (e.g. rejected `mode_state` payload).
    Rejected {
        code: String,
        message: String,
    },
    Error(String),
    Disconnected(String),
}

enum NetOutbound {
    State(PlayerNetState),
    CharSelect {
        character: CharacterChoice,
        appearance: CharacterAppearanceNet,
    },
    VehicleClaim {
        vehicle_id: u32,
        seat: u8,
    },
    VehicleRelease {
        vehicle_id: u32,
    },
    Fire {
        origin: [f32; 3],
        dir: [f32; 3],
        weapon_idx: u8,
    },
    Hit {
        target_id: u32,
        damage: f32,
        headshot: bool,
        killed: bool,
    },
    Respawn,
    ModeState(serde_json::Value),
    RaidState(serde_json::Value),
    GtaState(serde_json::Value),
    Extract {
        extraction: String,
        request_id: String,
        credits: u64,
        items: Vec<StashItemNet>,
    },
    StashSave {
        revision: u64,
        credits: u64,
        items: Vec<StashItemNet>,
        equipped: Vec<String>,
    },
    StashLoad,
    Disconnect,
}

pub struct NetClient {
    tx_out: Sender<NetOutbound>,
    rx_in: Receiver<NetInbound>,
    pub connected: bool,
    pub my_id: u32,
    pub lobby: String,
    #[allow(dead_code)]
    pub username: String,
    pub character: CharacterChoice,
    /// v0.2.3 appearance published through `char_select` and every `state`.
    pub appearance: CharacterAppearanceNet,
    /// Room requested on join; v3 adds [`RoomMode::Raid`].
    pub room_mode: RoomMode,
    /// Room mode descriptor negotiated on join, if the Worker speaks v2+.
    pub mode_config: Option<ModeConfig>,
    /// Server-anchored raid clock, present in protocol-3 RAID rooms.
    pub raid_session: Option<RaidSessionNet>,
    /// Latest raid snapshot (timer, extraction points, drops).
    pub raid_state: Option<RaidStateSnapshot>,
    /// Latest GTA city snapshot from a GTA room (protocol 3).
    pub gta_state: Option<GtaStateSnapshot>,
    /// Durable stash mirrored from the Worker's SQLite vault.
    pub stash: Option<StashNet>,
    /// Last server clock seen, unix ms.
    pub server_time: u64,
}

impl NetClient {
    /// Join a classic protocol-2 room (`GUNRACE` / `COOP_SIEGE` / `DEATHMATCH`)
    /// or the protocol-3 `GTA` open-city room.
    pub fn connect(
        sfu_url: &str,
        lobby: &str,
        username: &str,
        character: CharacterChoice,
        mode: GameMode,
    ) -> Self {
        Self::connect_room(sfu_url, lobby, username, character, RoomMode::from(mode))
    }

    /// Join a protocol-3 extraction raid room (1-4 players, 25 min clock).
    pub fn connect_raid(
        sfu_url: &str,
        lobby: &str,
        username: &str,
        character: CharacterChoice,
    ) -> Self {
        Self::connect_room(sfu_url, lobby, username, character, RoomMode::Raid)
    }

    pub fn connect_room(
        sfu_url: &str,
        lobby: &str,
        username: &str,
        character: CharacterChoice,
        room_mode: RoomMode,
    ) -> Self {
        let (tx_out, rx_out) = mpsc::channel::<NetOutbound>();
        let (tx_in, rx_in) = mpsc::channel::<NetInbound>();

        let base = sfu_url.trim_end_matches('/');
        let encoded_name: String = username
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(20)
            .collect();
        let clean_name = if encoded_name.is_empty() {
            "Player".to_string()
        } else {
            encoded_name
        };
        // `pid` is the durable stash key. The lobby username doubles as the
        // profile id in this prototype, so rejoining with the same name loads
        // the same credits / items / equipment.
        let url = format!(
            "{base}/ws?lobby={lobby}&name={clean_name}&char={}&v={PROTOCOL_VERSION}&mode={}&pid={clean_name}",
            character.as_str(),
            room_mode.as_wire()
        );

        std::thread::spawn(move || {
            run_ws_loop(&url, rx_out, tx_in);
        });

        Self {
            tx_out,
            rx_in,
            connected: false,
            my_id: 0,
            lobby: lobby.to_string(),
            username: clean_name,
            character,
            appearance: CharacterAppearanceNet::default(),
            room_mode,
            mode_config: None,
            raid_session: None,
            raid_state: None,
            gta_state: None,
            stash: None,
            server_time: 0,
        }
    }

    pub fn poll(&mut self) -> Vec<NetInbound> {
        let mut out = Vec::new();
        while let Ok(msg) = self.rx_in.try_recv() {
            match &msg {
                NetInbound::Connected {
                    my_id,
                    lobby,
                    mode,
                    raid_session,
                    raid_state,
                    gta_state,
                    stash,
                    server_time,
                    ..
                } => {
                    self.connected = true;
                    self.my_id = *my_id;
                    self.lobby = lobby.clone();
                    self.raid_session = raid_session.clone();
                    self.raid_state = raid_state.clone();
                    self.gta_state = gta_state.clone();
                    self.stash = stash.clone();
                    self.server_time = *server_time;
                    if let Some(cfg) = mode {
                        self.mode_config = Some(cfg.clone());
                    }
                }
                NetInbound::RaidState { snapshot } => {
                    self.raid_state = Some(snapshot.clone());
                }
                NetInbound::GtaState { snapshot } => {
                    self.gta_state = Some(snapshot.clone());
                }
                NetInbound::Stash { stash } | NetInbound::StashConflict { stash } => {
                    self.stash = Some(stash.clone());
                }
                NetInbound::Disconnected(_) | NetInbound::Error(_) => {
                    self.connected = false;
                    self.mode_config = None;
                    self.raid_session = None;
                    self.raid_state = None;
                    self.gta_state = None;
                    self.stash = None;
                }
                _ => {}
            }
            out.push(msg);
        }
        out
    }

    pub fn send_state(&self, state: PlayerNetState) {
        let _ = self.tx_out.send(NetOutbound::State(state));
    }

    pub fn send_char_select(&mut self, ch: CharacterChoice) {
        self.character = ch;
        let _ = self.tx_out.send(NetOutbound::CharSelect {
            character: ch,
            appearance: self.appearance,
        });
    }

    /// Publishes the v0.2.3 appearance through `char_select` so peers (and the
    /// lobby preview) see the new outfit immediately.
    pub fn send_appearance(&mut self, appearance: CharacterAppearanceNet) {
        self.appearance = appearance;
        let _ = self.tx_out.send(NetOutbound::CharSelect {
            character: self.character,
            appearance,
        });
    }

    /// Claims the driver seat of `vehicle_id` (0 is the only locked seat).
    pub fn send_vehicle_claim(&self, vehicle_id: u32) {
        let _ = self.tx_out.send(NetOutbound::VehicleClaim {
            vehicle_id,
            seat: 0,
        });
    }

    /// Releases a previously claimed driver seat.
    pub fn send_vehicle_release(&self, vehicle_id: u32) {
        let _ = self.tx_out.send(NetOutbound::VehicleRelease { vehicle_id });
    }

    pub fn send_fire(&self, origin: [f32; 3], dir: [f32; 3], weapon_idx: u8) {
        let _ = self.tx_out.send(NetOutbound::Fire {
            origin,
            dir,
            weapon_idx,
        });
    }

    pub fn send_hit(&self, target_id: u32, damage: f32, headshot: bool, killed: bool) {
        let _ = self.tx_out.send(NetOutbound::Hit {
            target_id,
            damage,
            headshot,
            killed,
        });
    }

    pub fn send_respawn(&self) {
        let _ = self.tx_out.send(NetOutbound::Respawn);
    }

    /// Broadcast a full mode snapshot (GUNRACE tiers/kills, COOP_SIEGE core/waves).
    /// The Worker only sequences and relays the opaque payload; gameplay rules
    /// decide what goes in it.
    #[allow(dead_code)]
    pub fn send_mode_state(&self, data: &ModeStateData) {
        let mode = self
            .mode_config
            .as_ref()
            .map(|cfg| cfg.id.clone())
            .unwrap_or_else(|| self.room_mode.as_wire().to_string());
        let _ = self.tx_out.send(NetOutbound::ModeState(serde_json::json!({
            "type": "mode_state",
            "mode": mode,
            "data": data.to_wire(),
        })));
    }

    /// Publish the raid snapshot: 25 min clock, extraction point status /
    /// countdown / signal smoke, and teammate-recoverable drops. The Worker
    /// validates extraction ids, assigns a sequence and relays to v3 peers.
    #[allow(dead_code)]
    pub fn send_raid_state(&self, state: &RaidNetState) {
        let _ = self.tx_out.send(NetOutbound::RaidState(serde_json::json!({
            "type": "raid_state",
            "data": state,
        })));
    }

    /// Publish the open-city snapshot on the `gta_state` channel. The Worker
    /// sequences it, persists the latest frame for late joiners (welcome) and
    /// relays it to every protocol-3 peer in the GTA room.
    #[allow(dead_code)]
    pub fn send_gta_state(&self, state: &GtaNetState) {
        let _ = self.tx_out.send(NetOutbound::GtaState(serde_json::json!({
            "type": "gta_state",
            "data": state,
        })));
    }

    /// Extract: credits and loot go to the durable stash. Returns the request id
    /// used for idempotent retries (the Worker drops duplicates).
    #[allow(dead_code)]
    pub fn send_extract(&self, extraction: &str, credits: u64, items: &[StashItemNet]) -> String {
        static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);
        let request_id = format!(
            "{}-{}-{}",
            self.my_id,
            extraction,
            NEXT_REQUEST.fetch_add(1, Ordering::Relaxed)
        );
        let _ = self.tx_out.send(NetOutbound::Extract {
            extraction: extraction.to_string(),
            request_id: request_id.clone(),
            credits,
            items: items.to_vec(),
        });
        request_id
    }

    /// Persist the full stash / equipped loadout with optimistic concurrency.
    /// Send the `revision` last received from the Worker; a stale revision
    /// produces [`NetInbound::StashConflict`] carrying the newer server copy.
    #[allow(dead_code)]
    pub fn send_stash_save(&self, stash: &StashNet) {
        let _ = self.tx_out.send(NetOutbound::StashSave {
            revision: stash.revision,
            credits: stash.credits,
            items: stash.items.clone(),
            equipped: stash.equipped.clone(),
        });
    }

    #[allow(dead_code)]
    pub fn send_stash_load(&self) {
        let _ = self.tx_out.send(NetOutbound::StashLoad);
    }

    pub fn disconnect(&mut self) {
        self.connected = false;
        let _ = self.tx_out.send(NetOutbound::Disconnect);
    }
}

fn set_socket_timeout<S>(ws: &mut WebSocket<MaybeTlsStream<S>>)
where
    S: std::io::Read + std::io::Write + 'static,
{
    let timeout = Some(Duration::from_millis(12));
    match ws.get_mut() {
        MaybeTlsStream::Plain(tcp) => {
            if let Some(s) = any_to_tcp(tcp) {
                let _ = s.set_read_timeout(timeout);
            }
        }
        MaybeTlsStream::Rustls(tls) => {
            if let Some(s) = any_to_tcp(tls.get_mut()) {
                let _ = s.set_read_timeout(timeout);
            }
        }
        _ => {}
    }
}

fn any_to_tcp<T: 'static>(val: &T) -> Option<&std::net::TcpStream> {
    (val as &dyn std::any::Any).downcast_ref::<std::net::TcpStream>()
}

fn run_ws_loop(url: &str, rx_out: Receiver<NetOutbound>, tx_in: Sender<NetInbound>) {
    static INIT_TLS: std::sync::Once = std::sync::Once::new();
    INIT_TLS.call_once(|| {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
    let (mut ws, _) = match tungstenite::connect(url) {
        Ok(ok) => ok,
        Err(err) => {
            let text = match &err {
                // The Worker rejects join conflicts (mode mismatch / full lobby)
                // with 4xx before the WebSocket upgrade.
                tungstenite::Error::Http(resp) => match resp.status().as_u16() {
                    400 => "JOIN REJECTED: INVALID LOBBY OR MODE REQUEST".to_string(),
                    409 => "JOIN REJECTED: ROOM MODE CONFLICT OR LOBBY FULL".to_string(),
                    code => format!("Connect failed: HTTP {code}"),
                },
                _ => format!("Connect failed: {err}"),
            };
            let _ = tx_in.send(NetInbound::Error(text));
            return;
        }
    };
    set_socket_timeout(&mut ws);

    loop {
        while let Ok(out) = rx_out.try_recv() {
            let json_str = match out {
                NetOutbound::Disconnect => {
                    let _ = ws.close(None);
                    let _ = tx_in.send(NetInbound::Disconnected("Disconnected".into()));
                    return;
                }
                NetOutbound::State(s) => {
                    let mut frame = serde_json::json!({
                        "type": "state",
                        "pos": s.pos,
                        "vel": s.vel,
                        "yaw": s.yaw,
                        "pitch": s.pitch,
                        "body_yaw": s.body_yaw,
                        "crouch_t": s.crouch_t,
                        "pre_jump_t": s.pre_jump_t,
                        "grounded": s.grounded,
                        "aim_blend": s.aim_blend,
                        "weapon_idx": s.weapon_idx,
                        "hp": s.hp,
                        "appearance": s.appearance.to_bytes(),
                    });
                    // Omit the vehicle payload entirely while on foot so a
                    // v0.2.2 peer's frame stays byte-identical.
                    if let Some(vehicle) = s.vehicle
                        && let Ok(value) = serde_json::to_value(&vehicle)
                    {
                        frame["vehicle"] = value;
                    }
                    frame.to_string()
                }
                NetOutbound::CharSelect {
                    character,
                    appearance,
                } => serde_json::json!({
                    "type": "char_select",
                    "character": character.as_str(),
                    "appearance": appearance.to_bytes(),
                })
                .to_string(),
                NetOutbound::VehicleClaim { vehicle_id, seat } => serde_json::json!({
                    "type": "vehicle_claim",
                    "vehicle_id": vehicle_id,
                    "seat": seat,
                })
                .to_string(),
                NetOutbound::VehicleRelease { vehicle_id } => serde_json::json!({
                    "type": "vehicle_release",
                    "vehicle_id": vehicle_id,
                })
                .to_string(),
                NetOutbound::Fire {
                    origin,
                    dir,
                    weapon_idx,
                } => serde_json::json!({
                    "type": "fire",
                    "origin": origin,
                    "dir": dir,
                    "weapon_idx": weapon_idx,
                })
                .to_string(),
                NetOutbound::Hit {
                    target_id,
                    damage,
                    headshot,
                    killed,
                } => serde_json::json!({
                    "type": "hit",
                    "target_id": target_id,
                    "damage": damage,
                    "headshot": headshot,
                    "killed": killed,
                })
                .to_string(),
                NetOutbound::Respawn => serde_json::json!({
                    "type": "respawn",
                })
                .to_string(),
                NetOutbound::ModeState(value) => value.to_string(),
                NetOutbound::RaidState(value) => value.to_string(),
                NetOutbound::GtaState(value) => value.to_string(),
                NetOutbound::Extract {
                    extraction,
                    request_id,
                    credits,
                    items,
                } => serde_json::json!({
                    "type": "raid_extract",
                    "extraction": extraction,
                    "request_id": request_id,
                    "credits": credits,
                    "items": items,
                })
                .to_string(),
                NetOutbound::StashSave {
                    revision,
                    credits,
                    items,
                    equipped,
                } => serde_json::json!({
                    "type": "stash_save",
                    "revision": revision,
                    "credits": credits,
                    "items": items,
                    "equipped": equipped,
                })
                .to_string(),
                NetOutbound::StashLoad => serde_json::json!({
                    "type": "stash_load",
                })
                .to_string(),
            };
            if ws.send(Message::Text(json_str.into())).is_err() {
                let _ = tx_in.send(NetInbound::Disconnected("Send failed".into()));
                return;
            }
        }

        match ws.read() {
            Ok(Message::Text(txt)) => {
                if let Some(ev) = parse_inbound(&txt) {
                    let _ = tx_in.send(ev);
                }
            }
            Ok(Message::Close(_)) => {
                let _ = tx_in.send(NetInbound::Disconnected("Lobby closed".into()));
                return;
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                // Normal 12ms poll timeout
            }
            Err(err) => {
                let _ = tx_in.send(NetInbound::Disconnected(format!("Connection lost: {err}")));
                return;
            }
        }
    }
}

/// v0.2.3 appearance mirror from a relayed presence frame; absent or malformed
/// values fall back to the default look so old peers never break parsing.
fn parse_appearance(value: Option<&serde_json::Value>) -> CharacterAppearanceNet {
    value
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

fn parse_inbound(txt: &str) -> Option<NetInbound> {
    let v: serde_json::Value = serde_json::from_str(txt).ok()?;
    let t = v.get("type")?.as_str()?;
    match t {
        "welcome" => {
            let my_id = v.get("id")?.as_u64()? as u32;
            let lobby = v.get("lobby")?.as_str()?.to_string();
            let peers: Vec<RemotePeerInit> = v
                .get("peers")
                .and_then(|p| serde_json::from_value(p.clone()).ok())
                .unwrap_or_default();
            let protocol = v.get("protocol").and_then(|p| p.as_u64()).unwrap_or(1) as u16;
            let mode = v
                .get("mode")
                .and_then(|m| serde_json::from_value::<ModeConfig>(m.clone()).ok());
            let mode_state = v.get("mode_state").and_then(parse_mode_state);
            let raid_session = v
                .get("raid_session")
                .and_then(|s| serde_json::from_value::<RaidSessionNet>(s.clone()).ok());
            let raid_state = v.get("raid_state").and_then(parse_raid_state);
            let gta_state = v.get("gta_state").and_then(parse_gta_state);
            let stash = v
                .get("stash")
                .filter(|s| !s.is_null())
                .and_then(|s| serde_json::from_value::<StashNet>(s.clone()).ok());
            let server_time = v.get("server_time").and_then(|t| t.as_u64()).unwrap_or(0);
            Some(NetInbound::Connected {
                my_id,
                lobby,
                peers,
                protocol,
                mode,
                mode_state,
                raid_session,
                raid_state,
                gta_state,
                stash,
                server_time,
            })
        }
        "peer_join" => Some(NetInbound::PeerJoin {
            id: v.get("id")?.as_u64()? as u32,
            name: v.get("name")?.as_str()?.to_string(),
            character: CharacterChoice::from_str(v.get("character")?.as_str()?),
            appearance: parse_appearance(v.get("appearance")),
        }),
        "peer_leave" => Some(NetInbound::PeerLeave {
            id: v.get("id")?.as_u64()? as u32,
        }),
        "char_select" => Some(NetInbound::CharSelect {
            id: v.get("id")?.as_u64()? as u32,
            character: CharacterChoice::from_str(v.get("character")?.as_str()?),
            appearance: parse_appearance(v.get("appearance")),
        }),
        "vehicle_lock" => Some(NetInbound::VehicleLock {
            vehicle_id: v.get("vehicle_id")?.as_u64()? as u32,
            holder: v.get("id")?.as_u64()? as u32,
            name: v
                .get("name")
                .and_then(|s| s.as_str())
                .unwrap_or("Player")
                .to_string(),
        }),
        "vehicle_claim" => Some(NetInbound::VehicleClaimResult {
            vehicle_id: v.get("vehicle_id")?.as_u64()? as u32,
            ok: v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false),
            holder: v.get("holder").and_then(|h| h.as_u64()).map(|h| h as u32),
        }),
        "vehicle_release" => Some(NetInbound::VehicleRelease {
            vehicle_id: v.get("vehicle_id")?.as_u64()? as u32,
            holder: v.get("id").and_then(|h| h.as_u64()).unwrap_or(0) as u32,
        }),
        "state" => {
            let id = v.get("id")?.as_u64()? as u32;
            let name = v
                .get("name")
                .and_then(|s| s.as_str())
                .unwrap_or("Player")
                .to_string();
            let ch = CharacterChoice::from_str(
                v.get("character").and_then(|s| s.as_str()).unwrap_or("sul"),
            );
            let state: PlayerNetState = serde_json::from_value(v).ok()?;
            Some(NetInbound::State {
                id,
                name,
                character: ch,
                state,
            })
        }
        "fire" => {
            let id = v.get("id")?.as_u64()? as u32;
            let origin: [f32; 3] = serde_json::from_value(v.get("origin")?.clone()).ok()?;
            let dir: [f32; 3] = serde_json::from_value(v.get("dir")?.clone()).ok()?;
            let weapon_idx = v.get("weapon_idx")?.as_u64()? as u8;
            Some(NetInbound::Fire {
                id,
                origin,
                dir,
                weapon_idx,
            })
        }
        "hit" => Some(NetInbound::Hit {
            from_id: v.get("id")?.as_u64()? as u32,
            from_name: v
                .get("name")
                .and_then(|s| s.as_str())
                .unwrap_or("Player")
                .to_string(),
            target_id: v.get("target_id")?.as_u64()? as u32,
            damage: v.get("damage")?.as_f64()? as f32,
            headshot: v.get("headshot").and_then(|b| b.as_bool()).unwrap_or(false),
            killed: v.get("killed").and_then(|b| b.as_bool()).unwrap_or(false),
        }),
        "respawn" => Some(NetInbound::Respawn {
            id: v.get("id")?.as_u64()? as u32,
        }),
        "mode_state" => Some(NetInbound::ModeState {
            snapshot: parse_mode_state(&v)?,
        }),
        "raid_state" => Some(NetInbound::RaidState {
            snapshot: parse_raid_state(&v)?,
        }),
        "gta_state" => Some(NetInbound::GtaState {
            snapshot: parse_gta_state(&v)?,
        }),
        "stash" => Some(NetInbound::Stash {
            stash: parse_stash(&v)?,
        }),
        "stash_conflict" => Some(NetInbound::StashConflict {
            stash: parse_stash(&v)?,
        }),
        "peer_extracted" => Some(NetInbound::PeerExtracted {
            id: v.get("id")?.as_u64()? as u32,
            name: v
                .get("name")
                .and_then(|s| s.as_str())
                .unwrap_or("Player")
                .to_string(),
            extraction: v
                .get("extraction")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_string(),
            credits: v.get("credits").and_then(|c| c.as_u64()).unwrap_or(0),
            duplicate: v
                .get("duplicate")
                .and_then(|d| d.as_bool())
                .unwrap_or(false),
        }),
        "error" => Some(NetInbound::Rejected {
            code: v
                .get("code")
                .and_then(|c| c.as_str())
                .unwrap_or("server_error")
                .to_string(),
            message: v
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("Server rejected the message")
                .to_string(),
        }),
        _ => None,
    }
}

fn parse_mode_state(v: &serde_json::Value) -> Option<ModeStateSnapshot> {
    Some(ModeStateSnapshot {
        seq: v.get("seq")?.as_u64()?,
        mode: v
            .get("mode")
            .and_then(|m| m.as_str())
            .unwrap_or_default()
            .to_string(),
        source_id: v.get("source")?.as_u64()? as u32,
        source_name: v
            .get("source_name")
            .and_then(|n| n.as_str())
            .unwrap_or("Player")
            .to_string(),
        data: ModeStateData::from_wire(v.get("data")?),
    })
}

fn parse_raid_state(v: &serde_json::Value) -> Option<RaidStateSnapshot> {
    Some(RaidStateSnapshot {
        seq: v.get("seq")?.as_u64()?,
        source_id: v.get("source").and_then(|s| s.as_u64()).unwrap_or(0) as u32,
        source_name: v
            .get("source_name")
            .and_then(|n| n.as_str())
            .unwrap_or("Player")
            .to_string(),
        ts: v.get("ts").and_then(|t| t.as_u64()).unwrap_or(0),
        state: serde_json::from_value(v.get("data")?.clone()).ok()?,
    })
}

fn parse_gta_state(v: &serde_json::Value) -> Option<GtaStateSnapshot> {
    Some(GtaStateSnapshot {
        seq: v.get("seq")?.as_u64()?,
        source_id: v.get("source").and_then(|s| s.as_u64()).unwrap_or(0) as u32,
        source_name: v
            .get("source_name")
            .and_then(|n| n.as_str())
            .unwrap_or("Player")
            .to_string(),
        ts: v
            .get("sent_at")
            .or_else(|| v.get("ts"))
            .and_then(|t| t.as_u64())
            .unwrap_or(0),
        state: serde_json::from_value(v.get("data")?.clone()).ok()?,
    })
}

fn parse_stash(v: &serde_json::Value) -> Option<StashNet> {
    serde_json::from_value(v.clone()).ok()
}

#[cfg(test)]
mod protocol_v3_tests {
    use super::*;

    const RAID_WELCOME: &str = r#"{
        "type": "welcome",
        "protocol": 3,
        "id": 3,
        "lobby": "1234",
        "name": "Player",
        "character": "sul",
        "server_time": 1767000000000,
        "mode": {
            "id": "RAID", "label": "RAID", "team_mode": "coop", "pve": true,
            "min_players": 1, "max_players": 4, "player_count": 2
        },
        "peers": [{ "id": 1, "name": "Alpha", "character": "sul", "state": null }],
        "raid_session": {
            "raid_id": "abc", "started_at": 1766999100000,
            "ends_at": 1767000600000, "duration_secs": 1500,
            "server_time": 1767000000000, "time_left_secs": 600
        },
        "raid_state": {
            "seq": 9, "source": 1, "source_name": "Alpha", "ts": 1767000000000,
            "data": {
                "time_left": 600.0, "phase": "live",
                "extractions": [{
                    "id": "MID_LEVELS_HELIPAD", "label": "MID-LEVELS HELIPAD",
                    "state": "open", "countdown": 45.0, "signal_smoke": true,
                    "smoke_color": "green"
                }],
                "drops": [{
                    "id": 4, "owner_id": 2, "owner_name": "Bravo",
                    "pos": [1.0, 2.0, 3.0], "credits": 250,
                    "items": [{ "id": "smg_mp5", "name": "MP5", "qty": 1, "value": 300 }],
                    "claimed_by": null
                }]
            }
        },
        "stash": {
            "player_id": "Player", "credits": 1200, "revision": 3,
            "items": [{ "id": "rifle_ak", "name": "AK", "qty": 1, "value": 900 }],
            "equipped": ["rifle_ak"], "updated_at": 1767000000000
        }
    }"#;

    #[test]
    fn raid_welcome_parses_session_state_and_stash() {
        let ev = parse_inbound(RAID_WELCOME).expect("welcome frame");
        let NetInbound::Connected {
            protocol,
            mode,
            raid_session,
            raid_state,
            stash,
            server_time,
            ..
        } = ev
        else {
            panic!("expected Connected");
        };
        assert_eq!(protocol, 3);
        assert_eq!(mode.as_ref().map(|m| m.id.as_str()), Some("RAID"));
        assert_eq!(mode.as_ref().and_then(|m| m.game_mode()), None);

        let session = raid_session.expect("raid session");
        assert_eq!(session.duration_secs, 1500);
        assert_eq!(session.time_left_secs(1_767_000_000_000), 600.0);
        assert_eq!(server_time, 1_767_000_000_000);

        let snapshot = raid_state.expect("raid state");
        assert_eq!(snapshot.seq, 9);
        assert_eq!(snapshot.state.recoverable_drops().count(), 1);
        let helipad = snapshot
            .state
            .extraction("MID_LEVELS_HELIPAD")
            .expect("helipad point");
        assert!(helipad.state_kind().is_usable());
        assert!(helipad.signal_smoke);

        let stash = stash.expect("stash");
        assert_eq!(stash.credits, 1200);
        assert_eq!(stash.revision, 3);
        assert_eq!(stash.equipped, vec!["rifle_ak".to_string()]);
    }

    #[test]
    fn raid_state_and_stash_frames_parse() {
        let raid = r#"{
            "type": "raid_state", "seq": 10, "source": 2, "source_name": "Bravo",
            "ts": 1767000001000,
            "data": {
                "time_left": 510.5, "phase": "live",
                "extractions": [{
                    "id": "MTR_EMERGENCY_EXIT", "label": "MTR EMERGENCY EXIT",
                    "state": "closing", "countdown": 12.0, "signal_smoke": true
                }],
                "drops": []
            }
        }"#;
        let NetInbound::RaidState { snapshot } = parse_inbound(raid).expect("raid frame") else {
            panic!("expected RaidState");
        };
        assert_eq!(snapshot.state.time_left, 510.5);
        assert_eq!(
            snapshot
                .state
                .extraction("MTR_EMERGENCY_EXIT")
                .map(|p| p.state_kind()),
            Some(engine_core::ExtractionState::Closing)
        );

        let stash = r#"{
            "type": "stash", "player_id": "Player", "credits": 1500,
            "revision": 4, "items": [], "equipped": ["smg_mp5"],
            "updated_at": 1767000002000, "extraction": "MID_LEVELS_HELIPAD"
        }"#;
        let NetInbound::Stash { stash } = parse_inbound(stash).expect("stash frame") else {
            panic!("expected Stash");
        };
        assert_eq!(stash.credits, 1500);
        assert_eq!(stash.revision, 4);

        let conflict = r#"{
            "type": "stash_conflict", "player_id": "Player", "credits": 900,
            "revision": 7, "items": [], "equipped": []
        }"#;
        assert!(matches!(
            parse_inbound(conflict),
            Some(NetInbound::StashConflict { .. })
        ));

        let extracted = r#"{
            "type": "peer_extracted", "id": 2, "name": "Bravo",
            "extraction": "STAR_FERRY_PIER_TUNNEL", "credits": 2400, "duplicate": false
        }"#;
        let NetInbound::PeerExtracted {
            name,
            extraction,
            credits,
            duplicate,
            ..
        } = parse_inbound(extracted).expect("peer_extracted frame")
        else {
            panic!("expected PeerExtracted");
        };
        assert_eq!(name, "Bravo");
        assert_eq!(extraction, "STAR_FERRY_PIER_TUNNEL");
        assert_eq!(credits, 2400);
        assert!(!duplicate);
    }

    #[test]
    fn protocol_two_welcome_has_no_raid_fields() {
        let v2 = r#"{
            "type": "welcome", "protocol": 2, "id": 1, "lobby": "1234",
            "name": "Player", "character": "sul", "peers": []
        }"#;
        let NetInbound::Connected {
            raid_session,
            raid_state,
            gta_state,
            stash,
            server_time,
            ..
        } = parse_inbound(v2).expect("v2 welcome")
        else {
            panic!("expected Connected");
        };
        assert!(raid_session.is_none());
        assert!(raid_state.is_none());
        assert!(gta_state.is_none());
        assert!(stash.is_none());
        assert_eq!(server_time, 0);
    }

    #[test]
    fn gta_welcome_and_state_frames_parse() {
        let welcome = r#"{
            "type": "welcome", "protocol": 3, "id": 2, "lobby": "4321",
            "name": "Player", "character": "sul", "peers": [],
            "mode": {
                "id": "GTA", "label": "GTA", "team_mode": "coop", "pve": true,
                "min_players": 1, "max_players": 4, "player_count": 1
            },
            "gta_state": {
                "seq": 4, "source": 1, "source_name": "Alpha",
                "sent_at": 1767000000000,
                "data": {
                    "phase": "contract", "cash": 5200, "reputation": 70,
                    "stash_credits": 1400, "heat_stars": 2, "heat": 31.0,
                    "tier": "patrol", "next_event_in": 120.0,
                    "mission": {
                        "id": "canal_courier", "fixer": "kieran_vance",
                        "phase": "active", "objective": 1, "objective_count": 3,
                        "objective_label": "CUT THE LEDGER VAN", "progress": 0.4,
                        "payout_cash": 2400, "payout_reputation": 60, "payout_stash": 800
                    },
                    "events": [{
                        "kind": "turf_war", "state": "active", "anchor": 0,
                        "time_left": 55.0, "reward_cash": 2200, "reward_reputation": 30
                    }]
                }
            }
        }"#;
        let NetInbound::Connected {
            mode, gta_state, ..
        } = parse_inbound(welcome).expect("gta welcome")
        else {
            panic!("expected Connected");
        };
        assert_eq!(
            mode.as_ref().and_then(|cfg| cfg.game_mode()),
            Some(GameMode::Gta)
        );
        let snapshot = gta_state.expect("welcome gta snapshot");
        assert_eq!(snapshot.seq, 4);
        assert_eq!(snapshot.ts, 1_767_000_000_000);
        assert_eq!(snapshot.state.cash, 5_200);
        assert_eq!(snapshot.state.heat_stars, 2);
        assert_eq!(
            snapshot.state.mission.as_ref().map(|m| m.id.as_str()),
            Some("canal_courier")
        );
        assert_eq!(snapshot.state.active_events().count(), 1);

        let frame = r#"{
            "type": "gta_state", "seq": 5, "source": 3, "source_name": "Bravo",
            "sent_at": 1767000001000,
            "data": { "phase": "free_roam", "cash": 6100, "heat_stars": 0 }
        }"#;
        let NetInbound::GtaState { snapshot } = parse_inbound(frame).expect("gta frame") else {
            panic!("expected GtaState");
        };
        assert_eq!(snapshot.seq, 5);
        assert_eq!(snapshot.source_id, 3);
        assert_eq!(snapshot.state.cash, 6_100);
        assert_eq!(snapshot.state.heat_stars, 0);
    }
}
