use engine_core::{
    GameMode, ModeConfig, ModeStateData, ModeStateSnapshot, PROTOCOL_VERSION,
};
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

pub const DEFAULT_SFU_URL: &str = "wss://gtcsa-sfu.econote.workers.dev";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharacterChoice {
    Sul,
    Botty,
    Ninja,
}

impl CharacterChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sul => "sul",
            Self::Botty => "botty",
            Self::Ninja => "ninja",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Sul => "Sul",
            Self::Botty => "Botty",
            Self::Ninja => "Ninja",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "botty" => Self::Botty,
            "ninja" => Self::Ninja,
            _ => Self::Sul,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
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
    },
    PeerJoin {
        id: u32,
        name: String,
        character: CharacterChoice,
    },
    PeerLeave {
        id: u32,
    },
    CharSelect {
        id: u32,
        character: CharacterChoice,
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
    CharSelect(CharacterChoice),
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
    /// Mode requested for the room (and returned by the Worker on join).
    pub mode: GameMode,
    /// Room mode descriptor negotiated on join, if the Worker speaks v2.
    pub mode_config: Option<ModeConfig>,
}

impl NetClient {
    pub fn connect(
        sfu_url: &str,
        lobby: &str,
        username: &str,
        character: CharacterChoice,
        mode: GameMode,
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
        let url = format!(
            "{base}/ws?lobby={lobby}&name={clean_name}&char={}&v={PROTOCOL_VERSION}&mode={}",
            character.as_str(),
            mode.as_wire()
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
            mode,
            mode_config: None,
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
                    ..
                } => {
                    self.connected = true;
                    self.my_id = *my_id;
                    self.lobby = lobby.clone();
                    if let Some(cfg) = mode {
                        self.mode_config = Some(cfg.clone());
                        if let Some(negotiated) = cfg.game_mode() {
                            self.mode = negotiated;
                        }
                    }
                }
                NetInbound::Disconnected(_) | NetInbound::Error(_) => {
                    self.connected = false;
                    self.mode_config = None;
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
        let _ = self.tx_out.send(NetOutbound::CharSelect(ch));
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
            .unwrap_or_else(|| self.mode.as_wire().to_string());
        let _ = self.tx_out.send(NetOutbound::ModeState(serde_json::json!({
            "type": "mode_state",
            "mode": mode,
            "data": data.to_wire(),
        })));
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
                NetOutbound::State(s) => serde_json::json!({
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
                })
                .to_string(),
                NetOutbound::CharSelect(ch) => serde_json::json!({
                    "type": "char_select",
                    "character": ch.as_str(),
                })
                .to_string(),
                NetOutbound::Fire { origin, dir, weapon_idx } => serde_json::json!({
                    "type": "fire",
                    "origin": origin,
                    "dir": dir,
                    "weapon_idx": weapon_idx,
                })
                .to_string(),
                NetOutbound::Hit { target_id, damage, headshot, killed } => serde_json::json!({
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
            Some(NetInbound::Connected {
                my_id,
                lobby,
                peers,
                protocol,
                mode,
                mode_state,
            })
        }
        "peer_join" => Some(NetInbound::PeerJoin {
            id: v.get("id")?.as_u64()? as u32,
            name: v.get("name")?.as_str()?.to_string(),
            character: CharacterChoice::from_str(v.get("character")?.as_str()?),
        }),
        "peer_leave" => Some(NetInbound::PeerLeave {
            id: v.get("id")?.as_u64()? as u32,
        }),
        "char_select" => Some(NetInbound::CharSelect {
            id: v.get("id")?.as_u64()? as u32,
            character: CharacterChoice::from_str(v.get("character")?.as_str()?),
        }),
        "state" => {
            let id = v.get("id")?.as_u64()? as u32;
            let name = v.get("name").and_then(|s| s.as_str()).unwrap_or("Player").to_string();
            let ch = CharacterChoice::from_str(v.get("character").and_then(|s| s.as_str()).unwrap_or("sul"));
            let state: PlayerNetState = serde_json::from_value(v).ok()?;
            Some(NetInbound::State { id, name, character: ch, state })
        }
        "fire" => {
            let id = v.get("id")?.as_u64()? as u32;
            let origin: [f32; 3] = serde_json::from_value(v.get("origin")?.clone()).ok()?;
            let dir: [f32; 3] = serde_json::from_value(v.get("dir")?.clone()).ok()?;
            let weapon_idx = v.get("weapon_idx")?.as_u64()? as u8;
            Some(NetInbound::Fire { id, origin, dir, weapon_idx })
        }
        "hit" => Some(NetInbound::Hit {
            from_id: v.get("id")?.as_u64()? as u32,
            from_name: v.get("name").and_then(|s| s.as_str()).unwrap_or("Player").to_string(),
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
