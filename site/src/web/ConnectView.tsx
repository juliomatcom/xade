import { useEffect, useState } from "react";
import { href } from "../i18n";
import { HowItWorks } from "./HowItWorks.tsx";
import { rich, useT } from "./useT.ts";
import { Providers } from "./Providers.tsx";
import type { ReconnectSnapshot } from "./reconnect.ts";
import type { Prepared } from "./rtc.ts";

export type Phase = "instructions" | "invalid" | "preparing" | "ready" | "awaiting" | "reconnect" | "closed" | "error";

/** Whether the answer was posted to the offer's worker. */
export type RelayState = "sending" | "sent" | "failed";

/** Two overlapping speech bubbles, like the "chats" icon that opens sessions on the desktop. */
export function ChatsIcon({ size = 20 }: { size?: number }) {
  return (
    <svg viewBox="0 0 24 24" width={size} height={size} fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M3.5 5.5h10v7h-5l-3 2.5v-2.5h-2z" />
      <path d="M10.5 15.5v1.5h4.5l3 2.5V17h2.5v-7h-4" />
    </svg>
  );
}

export function PhoneIcon({ size = 28 }: { size?: number }) {
  return (
    <svg viewBox="0 0 24 24" width={size} height={size} fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="7" y="2.5" width="10" height="19" rx="2" />
      <path d="M11 18.5h2" />
    </svg>
  );
}

export function Steps() {
  const t = useT();
  return (
    <ol className="steps">
      {(["step1", "step2", "step3", "step4"] as const).map((k) => (
        <li key={k}>
          <span>{rich(t(k))}</span>
        </li>
      ))}
    </ol>
  );
}

function Hero({ title }: { title: string }) {
  const t = useT();
  return (
    <>
      <div className="hero">
        <div className="hero-icon"><PhoneIcon /></div>
        <div className="hero-text">
          <h1>{title}</h1>
          <span className="pill">{t("pill")}</span>
        </div>
      </div>
      <Providers />
    </>
  );
}

/** Not paired: how to start, or why the last attempt ended. */
export function Welcome({ phase }: { phase: "instructions" | "invalid" | "closed" | "error" }) {
  const t = useT();
  return (
    <div className="card">
      <Hero title={t("title_welcome")} />
      <p className="muted">{t("welcome_intro")}</p>
      {phase === "invalid" && <p className="alert">{t("alert_invalid")}</p>}
      {phase === "closed" && <p className="alert">{t("alert_closed")}</p>}
      {phase === "error" && <p className="alert">{t("alert_error")}</p>}
      <HowItWorks />
      <Steps />
      <section className="promise">
        <p>{t("promise")}</p>
        <a className="cta" href={href("/#install")}>{t("get_desktop")}</a>
      </section>
    </div>
  );
}

/** Previously approved session: auto-retries dial-back with backoff, or lets the user tap Wi-Fi /pair. */
export function Reconnect({
  prepared,
  snapshot,
  onStop,
  onRetry,
  onForget,
}: {
  prepared: Prepared | null;
  snapshot: ReconnectSnapshot;
  onStop(): void;
  onRetry(): void;
  onForget(): void;
}) {
  const t = useT();
  // ICE/DTLS states are not React state: re-render once a second while the diagnostic shows.
  const showDiag = snapshot.attempt >= 3 || debugMode();
  const [, setTick] = useState(0);
  useEffect(() => {
    if (!showDiag) return;
    const timer = setInterval(() => setTick((n) => n + 1), 1_000);
    return () => clearInterval(timer);
  }, [showDiag]);
  const tapWifi = () => {
    if (prepared) window.open(prepared.pairUrl, "_blank");
  };

  if (snapshot.status === "tap_only") {
    return (
      <div className="card">
        <Hero title={t("title_reconnect")} />
        <p className="muted">{t("reconnect_intro")}</p>
        <button className="primary big" disabled={!prepared} onClick={tapWifi}>
          {prepared ? t("reconnect_btn") : t("preparing")}
        </button>
        <button onClick={onForget}>{t("forget_device")}</button>
      </div>
    );
  }

  if (snapshot.status === "refused") {
    return (
      <div className="card">
        <Hero title={t("title_reconnect")} />
        <p className="alert">{t("reconnect_refused")}</p>
        <button className="primary big" onClick={onForget}>
          {t("forget_device")}
        </button>
        <button onClick={onRetry}>{t("try_again")}</button>
      </div>
    );
  }

  if (snapshot.status === "stopped") {
    return (
      <div className="card">
        <Hero title={t("title_reconnect")} />
        <p className="muted">{t("reconnect_stopped")}</p>
        <p className="muted small">
          <HelpLink text={t("reconnect_help")} />
        </p>
        <button className="primary big" onClick={onRetry}>
          {t("try_again")}
        </button>
        <button onClick={onForget}>{t("forget_device")}</button>
      </div>
    );
  }

  return (
    <div className="card">
      <Hero title={t("title_reconnect")} />
      <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
        <span className="spinner" role="status" aria-label={t("reconnect_connecting")} />
        <p className="muted" style={{ margin: 0 }}>
          {snapshot.attempt > 1 ? t("reconnect_attempt", { n: snapshot.attempt }) : t("reconnect_connecting")}
        </p>
      </div>
      {snapshot.hint === "blocked" && (
        <>
          <p className="muted small">{t("reconnect_hint")}</p>
          <p className="muted small">
            <HelpLink text={t("reconnect_help")} />
          </p>
        </>
      )}
      {snapshot.hint === "slow" && <p className="muted small">{t("reconnect_slow")}</p>}
      {showDiag && <p className="muted small" style={{ fontFamily: "ui-monospace, monospace" }}>{diagnostic(snapshot, prepared)}</p>}
      <button disabled={!prepared} onClick={tapWifi}>
        {t("reconnect_wifi_btn")}
      </button>
      <button onClick={onStop}>{t("stop")}</button>
    </div>
  );
}

/** The troubleshooting link; its last word and the external icon never wrap apart. */
function HelpLink({ text }: { text: string }) {
  // Scripts without spaces (Chinese) keep just the last character with the icon.
  const space = text.lastIndexOf(" ");
  const cut = space >= 0 ? space + 1 : Math.max(0, text.length - 1);
  const head = text.slice(0, cut);
  const tail = text.slice(cut);
  return (
    <a href={TROUBLESHOOT_URL} target="_blank" rel="noopener">
      {head}
      <span style={{ whiteSpace: "nowrap" }}>
        {tail}
        <ExternalIcon />
      </span>
    </a>
  );
}

/** Marks a link that opens outside the page (arrow out of a square). */
function ExternalIcon() {
  return (
    <svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={{ marginLeft: 4, verticalAlign: "-1px" }}>
      <path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5" />
    </svg>
  );
}

/** The user guide's steps for a router port forward, the fix when reconnecting over mobile data fails. */
const TROUBLESHOOT_URL = "https://github.com/juliomatcom/xade-code/blob/main/docs/remote.md#forward-the-port-on-your-router-once";

/** True only when the browser reports mobile data (Chrome on Android); the LAN /pair page is unreachable then. */
function onCellular(): boolean {
  const conn = (navigator as Navigator & { connection?: { type?: string } }).connection;
  return conn?.type === "cellular";
}

function debugMode(): boolean {
  return typeof location !== "undefined" && new URLSearchParams(location.search).has("debug");
}

/** One untranslated line for bug reports: attempt, why the last one ended, current ICE/DTLS state. */
function diagnostic(snapshot: ReconnectSnapshot, prepared: Prepared | null): string {
  const ice = prepared?.pc.iceConnectionState ?? "-";
  const dtls = prepared?.pc.sctp?.transport.state ?? "-";
  // Each "label value" pair stays on one line; the line may only wrap between pairs.
  const pair = (label: string, value: string) => `${label}\u00a0${value}`.replaceAll(" ", "\u00a0");
  return [`#${snapshot.attempt}`, pair("last", snapshot.lastDetail ?? "-"), pair("ice", ice), pair("dtls", dtls)].join(" · ");
}

/** A link was scanned: connect, then confirm the code. */
export function Pairing({
  phase,
  prepared,
  sas,
  relay,
}: {
  phase: Phase;
  prepared: Prepared | null;
  sas: string | null;
  relay: RelayState | null;
}) {
  const t = useT();
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    if (!prepared) return;
    try {
      await navigator.clipboard.writeText(prepared.packedAnswer);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // Selecting the text by hand still works.
    }
  };
  const canShare = typeof navigator !== "undefined" && typeof navigator.share === "function";
  const share = async () => {
    if (!prepared) return;
    try {
      await navigator.share({ title: "Xade Code Remote answer", text: prepared.packedAnswer });
    } catch (e) {
      // Closing the share sheet is not an error.
      if (!(e instanceof DOMException && e.name === "AbortError")) throw e;
    }
  };
  return (
    <div className="card">
      <Hero title={t("title_connect")} />
      {phase === "awaiting" && sas ? (
        <>
          <p className="muted">{rich(t("confirm_code"))}</p>
          <div className="sas" aria-label={t("code_aria")}>{sas.split("").join(" ")}</div>
          <p className="muted small">{t("code_differs")}</p>
        </>
      ) : (
        <>
          <p className="muted small">{t("connect_help")}</p>
          {relay && <p className="muted small">{t(`relay_${relay}`)}</p>}
          <label className="field">
            <span>{t("answer")}</span>
            <textarea readOnly rows={3} value={prepared?.packedAnswer ?? ""} onFocus={(e) => e.currentTarget.select()} />
          </label>
          <button className={relay === "sent" ? undefined : "primary big"} onClick={copy} disabled={!prepared}>
            {!prepared ? t("preparing") : copied ? t("copied") : t("copy_answer")}
          </button>
          {canShare && <button onClick={share} disabled={!prepared}>{t("share_answer")}</button>}
          {!onCellular() && (
            <button
              disabled={!prepared}
              onClick={() => {
                if (prepared) window.open(prepared.pairUrl, "_blank");
              }}
            >
              {t("connect_wifi_btn")}
            </button>
          )}
          <p className="muted small">{t("code_hint")}</p>
        </>
      )}
    </div>
  );
}
