import { DurableObject } from "cloudflare:workers";

export interface Env {
  LOBBY_ROOM: DurableObjectNamespace<LobbyRoom>;
}

/** Wire protocol version emitted by this Worker for /ws connections. */
const PROTOCOL_VERSION = 2;
/** Oldest client protocol still accepted (legacy state-sync lobby, no modes). */
const MIN_PROTOCOL_VERSION = 1;

const VALID_CHARS = new Set(["sul", "botty", "ninja"]);

/** mode_state payloads are opaque to the Worker but bounded. */
const MAX_MODE_STATE_BYTES = 4096;

const ROOM_KEY = "room";
const MODE_STATE_KEY = "mode_state";

export type ModeId = "DEATHMATCH" | "GUNRACE" | "COOP_SIEGE";

interface ModeDef {
  id: ModeId;
  label: string;
  team_mode: "ffa" | "coop";
  pve: boolean;
  min_players: number;
  max_players: number;
}

/**
 * Room mode registry. Only GUNRACE (FFA 2-8) and COOP_SIEGE (PvE 2-4) are
 * version targets; DEATHMATCH stays as the legacy default so protocol-1
 * clients keep working. Gameplay rules live in the Rust client, not here.
 */
const MODES: Record<ModeId, ModeDef> = {
  DEATHMATCH: {
    id: "DEATHMATCH",
    label: "DEATHMATCH",
    team_mode: "ffa",
    pve: false,
    min_players: 1,
    max_players: 8,
  },
  GUNRACE: {
    id: "GUNRACE",
    label: "GUN RACE",
    team_mode: "ffa",
    pve: false,
    min_players: 2,
    max_players: 8,
  },
  COOP_SIEGE: {
    id: "COOP_SIEGE",
    label: "COOP SIEGE",
    team_mode: "coop",
    pve: true,
    min_players: 2,
    max_players: 4,
  },
};

interface StoredRoom {
  mode: ModeId;
  created_at: number;
}

interface StoredModeState {
  seq: number;
  mode: ModeId;
  source: number;
  source_name: string;
  ts: number;
  data: Record<string, unknown>;
}

interface PeerMeta {
  id: number;
  name: string;
  character: string;
  /** Negotiated wire protocol; attachments written by v1 Workers lack it. */
  protocol: number;
  state?: Record<string, unknown>;
}

function parseMode(raw: string | null): ModeId | undefined {
  if (!raw) return undefined;
  const up = raw.trim().toUpperCase();
  if (up === "DEATHMATCH" || up === "GUNRACE" || up === "COOP_SIEGE") {
    return up;
  }
  return undefined;
}

function parseProtocol(raw: string | null): number | null {
  if (raw === null || raw === "") return MIN_PROTOCOL_VERSION;
  const n = Number(raw);
  if (!Number.isInteger(n) || n < MIN_PROTOCOL_VERSION || n > PROTOCOL_VERSION) {
    return null;
  }
  return n;
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export class LobbyRoom extends DurableObject<Env> {
  private nextId = 1;
  private peers = new Map<WebSocket, PeerMeta>();
  private roomMode: ModeId | null = null;
  private modeState: StoredModeState | null = null;
  private modeStateSeq = 0;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    // Restore durable room mode + last mode_state snapshot before serving.
    this.ctx.blockConcurrencyWhile(async () => {
      const room = await this.ctx.storage.get<StoredRoom>(ROOM_KEY);
      if (room) {
        this.roomMode = room.mode;
      }
      const snapshot = await this.ctx.storage.get<StoredModeState>(MODE_STATE_KEY);
      if (snapshot) {
        this.modeState = snapshot;
        this.modeStateSeq = snapshot.seq;
      }
    });
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/info") {
      return this.infoResponse(url);
    }

    if (request.headers.get("Upgrade") !== "websocket") {
      return new Response("Expected WebSocket upgrade", { status: 426 });
    }

    const name = (url.searchParams.get("name") || "").trim().slice(0, 20);
    const charRaw = (url.searchParams.get("char") || "").trim().toLowerCase();
    const lobby = url.searchParams.get("lobby") || "0000";

    if (!name) {
      return new Response("Username is required", { status: 400 });
    }
    if (!VALID_CHARS.has(charRaw)) {
      return new Response("Character must be sul, botty, or ninja", { status: 400 });
    }

    const protocol = parseProtocol(url.searchParams.get("v"));
    if (protocol === null) {
      return new Response(
        `Unsupported protocol version (this Worker speaks v${MIN_PROTOCOL_VERSION}..v${PROTOCOL_VERSION})`,
        { status: 400, headers: { "X-GTCSA-Protocol": String(PROTOCOL_VERSION) } }
      );
    }

    // Protocol-1 clients predate room modes: they neither request nor observe one.
    const requestedMode = protocol >= 2 ? parseMode(url.searchParams.get("mode")) : undefined;
    if (protocol >= 2 && url.searchParams.get("mode") && !requestedMode) {
      return new Response("Mode must be DEATHMATCH, GUNRACE, or COOP_SIEGE", {
        status: 400,
        headers: { "X-GTCSA-Protocol": String(PROTOCOL_VERSION) },
      });
    }

    this.syncPeersFromRuntime();

    let mode: ModeId;
    if (this.roomMode) {
      if (requestedMode && requestedMode !== this.roomMode) {
        return new Response(`Room is already in ${this.roomMode} mode`, { status: 409 });
      }
      mode = this.roomMode;
    } else {
      mode = requestedMode ?? "DEATHMATCH";
      this.roomMode = mode;
      this.modeState = null;
      this.modeStateSeq = 0;
      const stored: StoredRoom = { mode, created_at: Date.now() };
      await this.ctx.storage.put(ROOM_KEY, stored);
    }

    const def = MODES[mode];
    if (this.peers.size >= def.max_players) {
      return new Response(`Lobby full (${def.max_players} players max for ${mode})`, {
        status: 409,
      });
    }

    const pair = new WebSocketPair();
    const [client, server] = Object.values(pair);

    const id = this.nextId++;
    const meta: PeerMeta = { id, name, character: charRaw, protocol };
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment(meta);
    this.peers.set(server, meta);

    const existingPeers = Array.from(this.peers.entries())
      .filter(([ws]) => ws !== server)
      .map(([, p]) => ({
        id: p.id,
        name: p.name,
        character: p.character,
        state: p.state ?? null,
      }));

    const welcome: Record<string, unknown> = {
      type: "welcome",
      protocol,
      id,
      lobby,
      name,
      character: charRaw,
      peers: existingPeers,
    };
    if (protocol >= 2) {
      welcome.mode = this.modeDescriptor(mode);
      welcome.mode_state = this.modeState;
    }

    server.send(JSON.stringify(welcome));

    this.broadcast(
      {
        type: "peer_join",
        id,
        name,
        character: charRaw,
      },
      server
    );

    return new Response(null, { status: 101, webSocket: client });
  }

  private infoResponse(url: URL): Response {
    const roster = Array.from(this.peers.values()).map((p) => ({
      id: p.id,
      name: p.name,
      character: p.character,
      protocol: p.protocol,
    }));
    return Response.json({
      service: "gtcsa-sfu",
      protocol: PROTOCOL_VERSION,
      lobby: url.searchParams.get("lobby"),
      mode: this.roomMode ? this.modeDescriptor(this.roomMode) : null,
      mode_state: this.modeState,
      count: roster.length,
      peers: roster,
    });
  }

  private modeDescriptor(mode: ModeId): ModeDef & { player_count: number } {
    return { ...MODES[mode], player_count: this.peers.size };
  }

  private syncPeersFromRuntime() {
    for (const ws of this.ctx.getWebSockets()) {
      if (!this.peers.has(ws)) {
        const att = ws.deserializeAttachment() as PeerMeta | null;
        if (att) {
          this.peers.set(ws, att);
          if (att.id >= this.nextId) {
            this.nextId = att.id + 1;
          }
        }
      }
    }
  }

  private broadcast(msg: Record<string, unknown>, exclude?: WebSocket) {
    const raw = JSON.stringify(msg);
    for (const ws of this.ctx.getWebSockets()) {
      if (ws === exclude) continue;
      try {
        ws.send(raw);
      } catch {
        // Socket closing
      }
    }
  }

  private sendTo(ws: WebSocket, msg: Record<string, unknown>) {
    try {
      ws.send(JSON.stringify(msg));
    } catch {
      // Socket closing
    }
  }

  /** mode_state is protocol-2 only: v1 clients cannot interpret it. */
  private broadcastModeState(snapshot: StoredModeState) {
    const raw = JSON.stringify({ type: "mode_state", ...snapshot });
    for (const ws of this.ctx.getWebSockets()) {
      const meta = this.peers.get(ws);
      if (!meta || (meta.protocol ?? 1) < 2) continue;
      try {
        ws.send(raw);
      } catch {
        // Socket closing
      }
    }
  }

  async webSocketMessage(ws: WebSocket, message: string | ArrayBuffer) {
    this.syncPeersFromRuntime();
    const meta = this.peers.get(ws);
    if (!meta || typeof message !== "string") return;

    let parsed: Record<string, unknown>;
    try {
      parsed = JSON.parse(message);
    } catch {
      return;
    }

    const msgType = parsed.type;
    if (msgType === "mode_state") {
      await this.handleModeState(ws, meta, parsed);
    } else if (msgType === "state") {
      meta.state = parsed;
      this.broadcast(
        {
          ...parsed,
          type: "state",
          id: meta.id,
          name: meta.name,
          character: meta.character,
        },
        ws
      );
    } else if (msgType === "char_select") {
      const ch = String(parsed.character || "").toLowerCase();
      if (VALID_CHARS.has(ch)) {
        meta.character = ch;
        ws.serializeAttachment(meta);
        this.broadcast({
          type: "char_select",
          id: meta.id,
          name: meta.name,
          character: ch,
        });
      }
    } else if (msgType === "fire" || msgType === "hit" || msgType === "respawn") {
      this.broadcast(
        {
          ...parsed,
          id: meta.id,
          name: meta.name,
        },
        ws
      );
    }
  }

  private async handleModeState(
    ws: WebSocket,
    meta: PeerMeta,
    parsed: Record<string, unknown>
  ) {
    if ((meta.protocol ?? 1) < 2) {
      this.sendTo(ws, {
        type: "error",
        code: "protocol_too_old",
        message: "mode_state requires protocol 2",
      });
      return;
    }
    if (!this.roomMode) {
      this.sendTo(ws, {
        type: "error",
        code: "mode_unset",
        message: "Room has no active mode",
      });
      return;
    }
    const msgMode = parseMode(typeof parsed.mode === "string" ? parsed.mode : null);
    if (msgMode !== this.roomMode) {
      this.sendTo(ws, {
        type: "error",
        code: "mode_mismatch",
        message: `Room mode is ${this.roomMode}`,
      });
      return;
    }
    if (!isPlainObject(parsed.data)) {
      this.sendTo(ws, {
        type: "error",
        code: "mode_state_invalid",
        message: "data must be a JSON object",
      });
      return;
    }
    const encoded = JSON.stringify(parsed.data);
    if (new TextEncoder().encode(encoded).length > MAX_MODE_STATE_BYTES) {
      this.sendTo(ws, {
        type: "error",
        code: "mode_state_too_large",
        message: `data exceeds ${MAX_MODE_STATE_BYTES} bytes`,
      });
      return;
    }

    this.modeStateSeq += 1;
    const snapshot: StoredModeState = {
      seq: this.modeStateSeq,
      mode: this.roomMode,
      source: meta.id,
      source_name: meta.name,
      ts: Date.now(),
      data: parsed.data,
    };
    this.modeState = snapshot;
    await this.ctx.storage.put(MODE_STATE_KEY, snapshot);
    this.broadcastModeState(snapshot);
  }

  async webSocketClose(ws: WebSocket) {
    this.syncPeersFromRuntime();
    const meta = this.peers.get(ws);
    this.peers.delete(ws);
    if (meta) {
      this.broadcast({
        type: "peer_leave",
        id: meta.id,
        name: meta.name,
      });
    }
    if (this.peers.size === 0) {
      // Empty rooms release their mode so a 4-digit code can host another mode.
      // Delete is issued without awaiting so a reconnecting peer's storage write
      // is ordered after it instead of racing the cleanup.
      this.roomMode = null;
      this.modeState = null;
      this.modeStateSeq = 0;
      this.nextId = 1;
      this.ctx.storage.delete([ROOM_KEY, MODE_STATE_KEY]).catch(() => {});
    }
  }

  async webSocketError(ws: WebSocket) {
    await this.webSocketClose(ws);
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);

    if (url.pathname === "/health") {
      return Response.json({
        ok: true,
        service: "gtcsa-sfu",
        protocol: PROTOCOL_VERSION,
      });
    }

    const lobbyMatch = url.pathname.match(/^\/lobby\/(\d{4})$/);
    if (lobbyMatch) {
      const stub = env.LOBBY_ROOM.get(env.LOBBY_ROOM.idFromName(lobbyMatch[1]));
      return stub.fetch(new Request(new URL(`/info?lobby=${lobbyMatch[1]}`, url.origin)));
    }

    if (url.pathname === "/ws") {
      const lobby = (url.searchParams.get("lobby") || "").trim();
      if (!/^\d{4}$/.test(lobby)) {
        return new Response("Invalid 4-digit lobby ID", { status: 400 });
      }
      const stub = env.LOBBY_ROOM.get(env.LOBBY_ROOM.idFromName(lobby));
      return stub.fetch(request);
    }

    return new Response(
      "GTCSA SFU Worker. Connect via /ws?lobby=1234&name=Player&char=sul&v=2&mode=GUNRACE",
      { status: 200 }
    );
  },
};
