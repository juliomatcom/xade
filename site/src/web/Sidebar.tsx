import { CliIcon } from "./Providers.tsx";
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
      <span className="row-icons">
        {s.kind === "multi" ? (
          [...new Set(s.members.map((m) => m.provider))].map((p) => <CliIcon key={p} provider={p} size={14} />)
        ) : (
          <CliIcon provider={s.provider} size={16} />
        )}
      </span>
      <span className="row-main">
        <span className="row-title">{s.title || t("untitled")}</span>
        <span className="row-sub">{s.workspace}</span>
      </span>
      {s.kind === "multi" && <span className="badge">{t("team")}</span>}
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
            <div className="note">
              <p>{t("side_note")}</p>
              <div className="nets">
                <span>
                  <LanIcon />
                  LAN
                </span>
                <span>
                  <WifiIcon />
                  WI-FI
                </span>
                <span>
                  <MobileIcon />
                  {t("net_mobile")}
                </span>
              </div>
            </div>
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

const ICON = {
  width: 18,
  height: 18,
  viewBox: "0 0 24 24",
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 1.6,
  "aria-hidden": true,
} as const;

function LanIcon() {
  return (
    <svg {...ICON}>
      <rect x="9" y="3" width="6" height="5" />
      <rect x="3" y="16" width="6" height="5" />
      <rect x="15" y="16" width="6" height="5" />
      <path d="M12 8v4M6 16v-4h12v4" />
    </svg>
  );
}

function WifiIcon() {
  return (
    <svg {...ICON}>
      <path d="M2 9a15 15 0 0 1 20 0M5 12.5a10 10 0 0 1 14 0M8.5 16a5 5 0 0 1 7 0" />
      <circle cx="12" cy="19.5" r="1" fill="currentColor" />
    </svg>
  );
}

function MobileIcon() {
  return (
    <svg {...ICON}>
      <rect x="7" y="2" width="10" height="20" />
      <path d="M11 18.5h2" />
    </svg>
  );
}
