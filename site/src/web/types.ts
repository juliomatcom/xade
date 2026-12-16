// The JSON wire protocol of crates/remote/src/proto.rs.

export type SessionKind = "single" | "multi";
export type RemoteStatus = "closed" | "starting" | "idle" | "streaming" | "needs_approval" | "error";
export type RemoteRole = "user" | "assistant" | "tool_call" | "tool_result" | "system";

/// What the phone can start a new session with (protocol 3).
export interface Launchers {
  workspaces: { id: string; name: string }[];
  providers: { id: string; name: string; models?: { id: string; label: string }[] }[];
  teams: { id: string; name: string; handles: string[]; providers: string[] }[];
}

export interface RemoteMemberSummary {
  session_id: string;
  handle: string;
  provider: string;
  model_id: string;
  status: RemoteStatus;
}

export interface RemoteSessionSummary {
  id: string;
  kind: SessionKind;
  is_open: boolean;
  title: string;
  workspace: string;
  provider: string | null;
  status: RemoteStatus;
  members: RemoteMemberSummary[];
  pending_permissions: number;
  updated_at: number;
}

export interface RemoteMessage {
  id: string;
  seq: number;
  role: RemoteRole;
  text: string;
  thinking?: string | null;
  tool_name?: string | null;
  tool_use_id?: string | null;
  tool_payload?: string | null;
  is_error?: boolean;
  created_at: number;
  sender_handle?: string | null;
}

export interface RemoteTeamMessage {
  id: string;
  seq: number;
  sender_handle: string | null;
  targets: string[];
  text: string;
  created_at: number;
}

export interface RemotePermission {
  request_id: string;
  session_id: string;
  tool_name: string;
  summary: string;
}

export interface RemoteMemberSnapshot {
  session_id: string;
  handle: string;
  status: RemoteStatus;
  messages: RemoteMessage[];
  live_text?: string | null;
  live_thinking?: number | null;
  pending_permissions: RemotePermission[];
  /// Older messages are stored than the snapshot holds (protocol 3).
  has_older?: boolean;
}

/// Where to page back from: a member's session id, or none for the single thread or Team feed.
export interface OlderCursor {
  thread?: string;
  before_seq: number;
}

export interface OlderPage {
  thread?: string | null;
  messages?: RemoteMessage[];
  team_messages?: RemoteTeamMessage[];
  has_older: boolean;
}

export type RemoteDelta =
  | { type: "status_changed"; member_id?: string; status: RemoteStatus }
  | { type: "text_delta"; member_id?: string; delta: string }
  | { type: "thinking_delta"; member_id?: string; tokens: number }
  | { type: "message_added"; member_id?: string; message: RemoteMessage }
  | { type: "team_message_added"; message: RemoteTeamMessage }
  | { type: "broadcast_paused"; paused: boolean; hops: number }
  | { type: "permission_requested"; member_id?: string; request: RemotePermission }
  | { type: "permission_resolved"; member_id?: string; request_id: string }
  | { type: "turn_complete"; member_id?: string }
  | { type: "error"; member_id?: string; message: string };

export type HostMsg =
  | { type: "disconnect"; reason: string }
  | { type: "ping" }
  | { type: "hello"; xade_version: string; protocol_version: number; reconnect_token?: string | null; voice_ready?: boolean }
  | { type: "transcribed"; job_id: string; text: string }
  | { type: "transcribe_failed"; job_id: string; error: string }
  | { type: "sessions"; items: RemoteSessionSummary[] }
  | {
      type: "session_snapshot";
      id: string;
      kind: SessionKind;
      messages: RemoteMessage[];
      live_text?: string | null;
      live_thinking?: number | null;
      pending_permissions?: RemotePermission[];
      team_messages?: RemoteTeamMessage[];
      member_snapshots?: RemoteMemberSnapshot[];
      broadcast_paused?: number | null;
      has_older?: boolean;
      team_has_older?: boolean;
    }
  | { type: "session_event"; id: string; kind: SessionKind; event: RemoteDelta }
  | { type: "uploaded"; upload_id: string; mention: string }
  | { type: "upload_failed"; upload_id: string; error: string }
  | ({ type: "launchers" } & Launchers)
  | { type: "created"; request_id: string; id: string; kind: SessionKind }
  | { type: "create_failed"; request_id: string; error: string }
  | { type: "older"; id: string; kind: SessionKind; pages: OlderPage[] };

export type ClientMsg =
  | { type: "subscribe"; id: string; kind: SessionKind }
  | { type: "send"; id: string; kind: SessionKind; text: string; steer: boolean }
  | { type: "interrupt"; id: string; kind: SessionKind }
  | { type: "respond_permission"; session_id: string; request_id: string; allow: boolean; enable_auto: boolean }
  | { type: "resume_broadcasts"; multi_id: string }
  | { type: "ping" }
  | { type: "pause" }
  | { type: "resume" }
  | { type: "upload"; upload_id: string; name: string; index: number; total: number; data: string }
  | { type: "transcribe"; job_id: string; index: number; total: number; data: string }
  | { type: "cancel_transcribe"; job_id: string }
  | { type: "new_session"; request_id: string; workspace_id: string; provider: string; model?: string }
  | { type: "new_multi"; request_id: string; workspace_id: string; team_id: string }
  | { type: "close"; id: string; kind: SessionKind }
  | { type: "load_older"; id: string; kind: SessionKind; cursors: OlderCursor[] }
  | { type: "disconnect" };
