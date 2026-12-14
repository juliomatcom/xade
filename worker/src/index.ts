import { DurableObject } from "cloudflare:workers";
import {
  PENDING_TTL_MS,
  allowRequest,
  bodyError,
  corsHeaders,
  isFresh,
  isValidChannel,
  oldestBeyondCap,
} from "./rules.ts";

interface Env {
  RELAY: DurableObjectNamespace<Relay>;
}

interface Pending {
  body: string;
  at: number;
}

export default {
  async fetch(request, env): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/health") return new Response("ok");

    const channel = /^\/m\/([^/]+)$/.exec(url.pathname)?.[1];
    if (!channel || !isValidChannel(channel)) return new Response("not found", { status: 404 });

    const cors = corsHeaders(request.headers.get("Origin"));
    const reply = (status: number, text = "") => new Response(text || null, { status, headers: cors });
    const stub = env.RELAY.get(env.RELAY.idFromName(channel));

    if (request.method === "OPTIONS") return reply(204);

    if (request.method === "GET") {
      if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") return reply(426, "upgrade required");
      return stub.fetch(request);
    }

    if (request.method === "POST") {
      const declared = Number(request.headers.get("Content-Length") ?? 0);
      if (declared > 1024) return reply(413, "too large");
      const body = await request.text();
      const error = bodyError(body);
      if (error) return reply(error, error === 413 ? "too large" : "bad body");
      return (await stub.post(body)) ? reply(202) : reply(429, "too many requests");
    }

    return new Response("not found", { status: 404 });
  },
} satisfies ExportedHandler<Env>;

export class Relay extends DurableObject<Env> {
  // Rate-limit state is in memory only; it resets if the object is evicted.
  private hits: number[] = [];

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    // Answered by the runtime without waking the object.
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  /** Called by the Worker: false when the channel is over its rate limit. */
  async post(body: string): Promise<boolean> {
    const now = Date.now();
    if (!allowRequest(this.hits, now)) return false;

    const sockets = this.ctx.getWebSockets();
    if (sockets.length === 0) {
      await this.ctx.storage.put<Pending>("pending", { body, at: now });
      await this.ctx.storage.setAlarm(now + PENDING_TTL_MS);
      return true;
    }
    for (const ws of sockets) {
      try {
        ws.send(body);
      } catch {
        // A dead socket is cleaned up by its close event.
      }
    }
    return true;
  }

  async fetch(_request: Request): Promise<Response> {
    const { 0: client, 1: server } = new WebSocketPair();
    const now = Date.now();
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment(now);

    const others = this.ctx.getWebSockets().filter((ws) => ws !== server);
    const known = [...others.map((ws) => ({ ws, at: ws.deserializeAttachment() as number })), { ws: server, at: now }];
    for (const { ws } of oldestBeyondCap(known)) ws.close(1000, "replaced");

    const pending = await this.ctx.storage.get<Pending>("pending");
    if (pending) {
      await this.ctx.storage.delete("pending");
      await this.ctx.storage.deleteAlarm();
      if (isFresh(pending.at, now)) server.send(pending.body);
    }
    return new Response(null, { status: 101, webSocket: client });
  }

  async alarm(): Promise<void> {
    await this.ctx.storage.delete("pending");
  }

  webSocketMessage(): void {
    // Only "ping" is meaningful, and the runtime answers it. Everything else is ignored.
  }

  webSocketClose(ws: WebSocket, code: number): void {
    try {
      ws.close(code >= 1000 && code < 1005 ? code : 1000);
    } catch {
      // Already closed.
    }
  }
}
