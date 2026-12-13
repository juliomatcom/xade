import { useEffect, useRef, useState } from "react";
import { href } from "../i18n";
import { HowItWorks } from "./HowItWorks.tsx";
import { rich, useT } from "./useT.ts";
import { Providers } from "./Providers.tsx";
import type { Prepared } from "./rtc.ts";

export type Phase = "instructions" | "invalid" | "preparing" | "ready" | "awaiting" | "reconnect" | "closed" | "error";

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

const RECONNECT_TIMEOUT_MS = 20_000;

/** Previously approved session: one tap reconnects without scanning a new QR code (same Wi-Fi). */
export function Reconnect({
  prepared,
  failed,
  onRetry,
  onForget,
}: {
  prepared: Prepared | null;
  failed?: boolean;
  onRetry(): void;
  onForget(): void;
}) {
  const t = useT();
  const [connecting, setConnecting] = useState(false);
  const [unreachable, setUnreachable] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  useEffect(() => {
    clearTimeout(timer.current);
    setConnecting(false);
    setUnreachable(false);
    return () => clearTimeout(timer.current);
  }, [prepared, failed]);

  const tapReconnect = () => {
    if (!prepared) return;
    window.open(prepared.pairUrl, "_blank");
    setConnecting(true);
    setUnreachable(false);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      setConnecting(false);
      setUnreachable(true);
    }, RECONNECT_TIMEOUT_MS);
  };

  const isUnreachable = unreachable || Boolean(failed);

  return (
    <div className="card">
      <Hero title={t("title_reconnect")} />
      <p className="muted">{t("reconnect_intro")}</p>
      {isUnreachable && <p className="alert">{t("reconnect_unreachable")}</p>}
      {isUnreachable ? (
        <button className="primary big" onClick={onRetry}>
          {t("try_again")}
        </button>
      ) : (
        <button className="primary big" disabled={!prepared || connecting} onClick={tapReconnect}>
          {!prepared ? t("preparing") : connecting ? t("reconnect_connecting") : t("reconnect_btn")}
        </button>
      )}
      <button onClick={onForget}>{t("forget_device")}</button>
    </div>
  );
}

/** A link was scanned: connect, then confirm the code. */
export function Pairing({ phase, prepared, sas }: { phase: Phase; prepared: Prepared | null; sas: string | null }) {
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
          <p className="muted">{t("same_network")}</p>
          <button
            className="primary big"
            disabled={!prepared}
            onClick={() => {
              if (prepared) window.open(prepared.pairUrl, "_blank");
            }}
          >
            {prepared ? t("connect_btn") : t("preparing")}
          </button>
          <p className="muted small">{t("code_hint")}</p>
          <p className="muted small">{t("connect_help")}</p>
          <label className="field">
            <span>{t("answer")}</span>
            <textarea readOnly rows={3} value={prepared?.packedAnswer ?? ""} onFocus={(e) => e.currentTarget.select()} />
          </label>
          <button onClick={copy} disabled={!prepared}>{copied ? t("copied") : t("copy_answer")}</button>
          {canShare && <button onClick={share} disabled={!prepared}>{t("share_answer")}</button>}
        </>
      )}
    </div>
  );
}
