# xade-relay

A blind relay on Cloudflare Workers + Durable Objects. The phone POSTs one small
encrypted blob (its WebRTC answer) to `/m/<channel>`; the desktop holds a hibernated
WebSocket on the same channel and receives it. If the desktop is not connected, the
blob waits for up to 120 s.

The Worker never sees plaintext and holds no keys: the channel id and the blob are
derived and sealed on the devices. It does not log request bodies. Wire format:
`crates/remote/src/worker.rs`.

Tests (Node 22.6+, no build step):

    npm install
    npm test        # rules.ts unit tests
    npm run check   # tsc --noEmit

Deploying needs a Cloudflare account: run `npx wrangler login` or set
`CLOUDFLARE_API_TOKEN`, then `npm run deploy`. It deploys to
`https://relay.xadecode.workers.dev`, the default `remote.worker_url`.
