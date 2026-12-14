// Pure rules for the relay Worker. No dependencies, so Node can test them directly.

export const MAX_BODY = 1024;
export const PENDING_TTL_MS = 120_000;
export const RATE_LIMIT = 20;
export const RATE_WINDOW_MS = 60_000;
export const MAX_SOCKETS = 4;

export function isValidChannel(channel: string): boolean {
  return /^[0-9a-f]{64}$/.test(channel);
}

/** HTTP status for a rejected body, or null when it is acceptable. */
export function bodyError(body: string): 400 | 413 | null {
  if (body.length > MAX_BODY) return 413;
  if (!/^[A-Za-z0-9_-]+$/.test(body)) return 400;
  return null;
}

export function isAllowedOrigin(origin: string | null): boolean {
  if (!origin) return false;
  return (
    origin === "https://xadecode.com" ||
    origin === "https://www.xadecode.com" ||
    /^http:\/\/(localhost|127\.0\.0\.1):\d+$/.test(origin)
  );
}

export function corsHeaders(origin: string | null): Record<string, string> {
  if (!origin || !isAllowedOrigin(origin)) return {};
  return {
    "Access-Control-Allow-Origin": origin,
    "Access-Control-Allow-Methods": "POST, OPTIONS",
    "Access-Control-Allow-Headers": "Content-Type",
    "Access-Control-Max-Age": "600",
    Vary: "Origin",
  };
}

/** Sliding-window limiter: prunes `hits` in place and records `now` when allowed. */
export function allowRequest(hits: number[], now: number): boolean {
  while (hits.length > 0 && now - hits[0]! >= RATE_WINDOW_MS) hits.shift();
  if (hits.length >= RATE_LIMIT) return false;
  hits.push(now);
  return true;
}

export function isFresh(at: number, now: number): boolean {
  return now - at < PENDING_TTL_MS;
}

/** The oldest items beyond `max`. Ties keep list order, so put the newest item last. */
export function oldestBeyondCap<T extends { at: number }>(items: T[], max = MAX_SOCKETS): T[] {
  const sorted = [...items].sort((a, b) => a.at - b.at);
  return sorted.slice(0, Math.max(0, sorted.length - max));
}
