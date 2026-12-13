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
        {group("Open sessions", open)}
        {group("Recent", recent)}
        {sorted.length === 0 && <p className="muted pad">No sessions yet.</p>}
      </aside>
    </>
  );
}
