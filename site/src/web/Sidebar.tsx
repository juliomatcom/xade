import { useT } from "./useT.ts";
import type { RemoteSessionSummary, RemoteStatus } from "./types.ts";

export function Dot({ status }: { status: RemoteStatus }) {
  const t = useT();
  const cls = status === "streaming" || status === "starting" ? "running" : status === "needs_approval" ? "approval" : status === "error" ? "error" : "idle";
  return <span className={`dot ${cls}`} title={t(`st_${status}`)} />;
}

function Row({ s, active, onPick }: { s: RemoteSessionSummary; active: boolean; onPick: () => void }) {
  const t = useT();
  return (
    <button className={`row${active ? " active" : ""}`} onClick={onPick}>
      <Dot status={s.status} />
      <span className="row-main">
        <span className="row-title">{s.title || t("untitled")}</span>
        <span className="row-sub">{s.workspace}</span>
      </span>
      <span className="badge">{s.kind === "multi" ? t("team") : (s.provider ?? "")}</span>
      {s.pending_permissions > 0 && <span className="badge warn-badge">{s.pending_permissions}</span>}
    </button>
  );
}

export function Sidebar(props: {
  sessions: RemoteSessionSummary[];
  activeId: string | null;
  open: boolean;
  collapsed: boolean;
  connected: boolean;
  onPick(s: RemoteSessionSummary): void;
  onClose(): void;
}) {
  const t = useT();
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
      <aside className={`sidebar${props.open ? " open" : ""}${props.collapsed ? " collapsed" : ""}`}>
        <div className="side-head">
          <span>{t("sessions")}</span>
          <span className="badge">{sorted.length}</span>
        </div>
        {!props.connected ? (
          <>
            <section>
              <h2>{t("open_sessions")}</h2>
              <p className="side-empty">{t("nothing_yet")}</p>
            </section>
            <section>
              <h2>{t("recent")}</h2>
              <p className="side-empty">{t("nothing_yet")}</p>
            </section>
            <p className="note">{t("side_note")}</p>
          </>
        ) : (
          <>
            {group(t("open_sessions"), open)}
            {group(t("recent"), recent)}
            {sorted.length === 0 && <p className="side-empty">{t("no_sessions")}</p>}
          </>
        )}
      </aside>
    </>
  );
}
