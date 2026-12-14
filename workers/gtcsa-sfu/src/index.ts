import { DurableObject } from "cloudflare:workers";

export interface Env {
  LOBBY_ROOM: DurableObjectNamespace<LobbyRoom>;
}

const VALID_CHARS = new Set(["sul", "botty", "ninja", "swat", "scifi", "punk"]);

interface PeerMeta {
  id: number;
  name: string;
  character: string;
  state?: Record<string, unknown>;
}

export class LobbyRoom extends DurableObject<Env> {
  private nextId = 1;
  private peers = new Map<WebSocket, PeerMeta>();

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/info") {
      const roster = Array.from(this.peers.values()).map((p) => ({
        id: p.id,
        name: p.name,
        character: p.character,
      }));
      return Response.json({ count: roster.length, peers: roster });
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
      return new Response("Character must be sul, botty, ninja, swat, scifi, or punk", { status: 400 });
    }

    const pair = new WebSocketPair();
    const [client, server] = Object.values(pair);

    const id = this.nextId++;
    const meta: PeerMeta = { id, name, character: charRaw };
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment(meta);
    this.peers.set(server, meta);

    // Ensure in-memory map also includes any hibernated sockets
    this.syncPeersFromRuntime();

    const existingPeers = Array.from(this.peers.entries())
      .filter(([ws]) => ws !== server)
      .map(([, p]) => ({
        id: p.id,
        name: p.name,
        character: p.character,
        state: p.state ?? null,
      }));

    server.send(
      JSON.stringify({
        type: "welcome",
        id,
        lobby,
        name,
        character: charRaw,
        peers: existingPeers,
      })
    );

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
    if (msgType === "state") {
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
  }

  async webSocketError(ws: WebSocket) {
    await this.webSocketClose(ws);
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);

    if (url.pathname === "/health") {
      return Response.json({ ok: true, service: "gtcsa-sfu" });
    }

    const lobbyMatch = url.pathname.match(/^\/lobby\/(\d{4})$/);
    if (lobbyMatch) {
      const stub = env.LOBBY_ROOM.get(env.LOBBY_ROOM.idFromName(lobbyMatch[1]));
      return stub.fetch(new Request(new URL("/info", url.origin)));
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
      "GTCSA SFU Worker. Connect via /ws?lobby=1234&name=Player&char=sul",
      { status: 200 }
    );
  },
};
