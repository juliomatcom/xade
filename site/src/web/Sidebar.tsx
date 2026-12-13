import type { RemoteSessionSummary, RemoteStatus } from "./types.ts";

export function Dot({ status }: { status: RemoteStatus }) {
  const cls = status === "streaming" || status === "starting" ? "running" : status === "needs_approval" ? "approval" : status === "error" ? "error" : "idle";
  return <span className={`dot ${cls}`} title={status} />;
}

function Row({ s, active, onPick }: { s: RemoteSessionSummary; active: boolean; onPick: () => void }) {
  return (
    <button className={`row${active ? " active" : ""}`} onClick={onPick}>
      <Dot status={s.status} />
      <span className="row-main">
        <span className="row-title">{s.title || "Untitled"}</span>
        <span className="row-sub">{s.workspace}</span>
      </span>
      <span className="badge">{s.kind === "multi" ? "Team" : (s.provider ?? "")}</span>
      {s.pending_permissions > 0 && <span className="badge warn-badge">{s.pending_permissions}</span>}
    </button>
  );
}

export function Sidebar(props: {
  sessions: RemoteSessionSummary[];
  activeId: string | null;
  open: boolean;
  connected: boolean;
  onPick(s: RemoteSessionSummary): void;
  onClose(): void;
}) {
  const sorted = [...props.sessions].sort((a, b) => b.updated_at - a.updated_at);
  const open = sorted.filter((s) => s.is_open);
  const recent = sorted.filter((s) => !s.is_open);
  const group = (label: string, items: RemoteSessionSummary[]) =>
    items.length > 0 && (
      <section>
        <h2>{label}</h2>
        {items.map((s) => (
          <Row key={s.id} s={s} active={s.id === props.activeId} onPick={() => props.onPick(s)} />
        ))}
      </section>
    );
  return (
    <>
      {props.open && <div className="scrim" onClick={props.onClose} />}
      <aside className={`sidebar${props.open ? " open" : ""}`}>
        <div className="side-head">
          <span>Sessions</span>
          <span className="badge">{sorted.length}</span>
        </div>
        {!props.connected ? (
          <>
            <section>
              <h2>Open sessions</h2>
              <p className="side-empty">Nothing yet</p>
            </section>
            <section>
              <h2>Recent</h2>
              <p className="side-empty">Nothing yet</p>
            </section>
            <p className="note">
              Connect Xade Desktop on the same Wi-Fi to see your open and stored sessions here: solo chats and
              multi-model teams.
            </p>
          </>
        ) : (
          <>
            {group("Open sessions", open)}
            {group("Recent", recent)}
            {sorted.length === 0 && <p className="side-empty">No sessions yet.</p>}
          </>
        )}
      </aside>
    </>
  );
}
