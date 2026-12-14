// What the page knows about the desktop: the session list and the subscribed session, folded
// from host messages. Pure, so the node tests can drive it.

import type {
  HostMsg,
  Launchers,
  RemoteDelta,
  RemoteMessage,
  RemotePermission,
  RemoteSessionSummary,
  RemoteStatus,
  RemoteTeamMessage,
  SessionKind,
} from "./types.ts";

/// A transcript and what is in flight on it: one single session, or one member of a team.
export interface Thread {
  status: RemoteStatus;
  messages: RemoteMessage[];
  liveText: string;
  liveThinking: number | null;
  permissions: RemotePermission[];
}

export interface Opened {
  id: string;
  kind: SessionKind;
  thread: Thread;
  teamMessages: RemoteTeamMessage[];
  /// Team members by session id, with their handle.
  members: Record<string, { handle: string; thread: Thread }>;
  paused: number | null;
  error: string | null;
}

export interface State {
  hello: boolean;
  /// The desktop's protocol version, from its hello (0 before it).
  protocol: number;
  /// The desktop's Xade Code version, from its hello ("" before it).
  desktopVersion: string;
  sessions: RemoteSessionSummary[];
  opened: Opened | null;
  /// The desktop could not open the session just asked for.
  notice: string | null;
  /// What a new session can start with; null until the desktop sends it (protocol 3).
  launchers: Launchers | null;
}

export const initialState: State = { hello: false, protocol: 0, desktopVersion: "", sessions: [], opened: null, notice: null, launchers: null };

const emptyThread = (status: RemoteStatus = "idle"): Thread => ({
  status,
  messages: [],
  liveText: "",
  liveThinking: null,
  permissions: [],
});

function applyToThread(t: Thread, e: RemoteDelta): Thread {
  switch (e.type) {
    case "status_changed":
      return { ...t, status: e.status };
    case "text_delta":
      return { ...t, liveText: t.liveText + e.delta };
    case "thinking_delta":
      return { ...t, liveThinking: e.tokens };
    case "message_added": {
      if (t.messages.some((m) => m.id === e.message.id)) return t;
      // A finished assistant block replaces the text that was streaming it.
      const done = e.message.role === "assistant";
      return {
        ...t,
        messages: [...t.messages, e.message],
        liveText: done ? "" : t.liveText,
        liveThinking: done ? null : t.liveThinking,
      };
    }
    case "permission_requested":
      return { ...t, permissions: [...t.permissions.filter((p) => p.request_id !== e.request.request_id), e.request] };
    case "permission_resolved":
      return { ...t, permissions: t.permissions.filter((p) => p.request_id !== e.request_id) };
    case "turn_complete":
      return { ...t, liveText: "", liveThinking: null };
    default:
      return t;
  }
}

export function applyEvent(o: Opened, e: RemoteDelta): Opened {
  switch (e.type) {
    case "team_message_added":
      return o.teamMessages.some((m) => m.id === e.message.id)
        ? o
        : { ...o, teamMessages: [...o.teamMessages, e.message] };
    case "broadcast_paused":
      return { ...o, paused: e.paused ? e.hops : null };
    case "error":
      return e.member_id ? o : { ...o, error: e.message };
    default: {
      const memberId = "member_id" in e ? e.member_id : undefined;
      if (memberId) {
        const m = o.members[memberId];
        if (!m) return o;
        return { ...o, members: { ...o.members, [memberId]: { ...m, thread: applyToThread(m.thread, e) } } };
      }
      return { ...o, thread: applyToThread(o.thread, e) };
    }
  }
}

export function reduce(state: State, msg: HostMsg): State {
  switch (msg.type) {
    case "disconnect":
    case "ping":
    case "uploaded":
    case "upload_failed":
    case "created":
    case "create_failed":
      return state;
    case "launchers": {
      const { type: _, ...launchers } = msg;
      return { ...state, launchers };
    }
    case "hello":
      return { ...state, hello: true, protocol: msg.protocol_version, desktopVersion: msg.xade_version };
    case "sessions": {
      // The sidebar's status also drives the open session's header and composer.
      const items = msg.items;
      return { ...state, sessions: items };
    }
    case "session_snapshot": {
      const members: Opened["members"] = {};
      for (const m of msg.member_snapshots ?? []) {
        members[m.session_id] = {
          handle: m.handle,
          thread: {
            status: m.status,
            messages: m.messages,
            liveText: m.live_text ?? "",
            liveThinking: m.live_thinking ?? null,
            permissions: m.pending_permissions,
          },
        };
      }
      const summary = state.sessions.find((s) => s.id === msg.id);
      return {
        ...state,
        notice: null,
        opened: {
          id: msg.id,
          kind: msg.kind,
          thread: {
            ...emptyThread(summary?.status ?? "idle"),
            messages: msg.messages,
            liveText: msg.live_text ?? "",
            liveThinking: msg.live_thinking ?? null,
            permissions: msg.pending_permissions ?? [],
          },
          teamMessages: msg.team_messages ?? [],
          members,
          paused: msg.broadcast_paused ?? null,
          error: null,
        },
      };
    }
    case "session_event":
      if (!state.opened || state.opened.id !== msg.id) {
        // An error for a session that never opened is the answer to a failed subscribe.
        return msg.event.type === "error" && !msg.event.member_id ? { ...state, notice: msg.event.message } : state;
      }
      return { ...state, opened: applyEvent(state.opened, msg.event) };
  }
}
