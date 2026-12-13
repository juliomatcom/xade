// The Team tab's feed: the user's prompts, model-to-model broadcasts and every member's finished
// replies, in one chronological list. Pure, so the node tests can drive it.

import type { Opened } from "./store.ts";

export type TeamFeedItem =
  | { kind: "user"; id: string; text: string; targets: string[]; created_at: number; seq: number }
  | { kind: "broadcast"; id: string; text: string; handle: string; targets: string[]; created_at: number; seq: number }
  | { kind: "member"; id: string; text: string; handle: string; sessionId: string; created_at: number; seq: number };

// Same second: the prompt, then the replies it caused, then the broadcasts those replies emitted.
const RANK = { user: 0, member: 1, broadcast: 2 } as const;

// Strips <broadcast>...</broadcast> blocks (already shown separately as broadcast items).
const BROADCAST_RE = /<broadcast\b[^>]*>[\s\S]*?<\/broadcast>/gi;

export function buildTeamFeed(opened: Pick<Opened, "teamMessages" | "members">): TeamFeedItem[] {
  const items: TeamFeedItem[] = [];
  for (const m of opened.teamMessages) {
    if (m.sender_handle === null) items.push({ kind: "user", id: m.id, text: m.text, targets: m.targets, created_at: m.created_at, seq: m.seq });
    else items.push({ kind: "broadcast", id: m.id, text: m.text, handle: m.sender_handle, targets: m.targets, created_at: m.created_at, seq: m.seq });
  }
  for (const [sessionId, member] of Object.entries(opened.members)) {
    for (const m of member.thread.messages) {
      if (m.role !== "assistant") continue;
      const text = m.text.replace(BROADCAST_RE, "").trim();
      if (!text) continue;
      items.push({ kind: "member", id: `${sessionId}:${m.id}`, text, handle: member.handle, sessionId, created_at: m.created_at, seq: m.seq });
    }
  }
  return items.sort((a, b) => a.created_at - b.created_at || RANK[a.kind] - RANK[b.kind] || a.seq - b.seq);
}

/** Members with a turn in flight, with whatever they have streamed so far. */
export function liveMembers(opened: Pick<Opened, "members">) {
  return Object.entries(opened.members)
    .filter(([, m]) => m.thread.status === "starting" || m.thread.status === "streaming" || m.thread.liveText !== "")
    .map(([sessionId, m]) => ({ sessionId, handle: m.handle, text: m.thread.liveText }));
}
