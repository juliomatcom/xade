import { useState } from "react";
import type { Prepared } from "./rtc.ts";

export type Phase = "instructions" | "invalid" | "preparing" | "ready" | "awaiting" | "closed" | "error";

export function PhoneIcon({ size = 28 }: { size?: number }) {
  return (
    <svg viewBox="0 0 24 24" width={size} height={size} fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="7" y="2.5" width="10" height="19" rx="2" />
      <path d="M11 18.5h2" />
    </svg>
  );
}

export function Steps() {
  return (
    <ol className="steps">
      <li>Connect your phone and your computer to the same Wi-Fi network.</li>
      <li>
        In Xade Desktop, click the mobile icon in the top bar (or open the menu and choose <b>Remote Relay</b>), then click{" "}
        <b>Start sharing</b>.
      </li>
      <li>Scan the QR code shown on your computer.</li>
      <li>Click <b>Allow</b> on your computer only if it shows the same 4-digit code as this page.</li>
    </ol>
  );
}

function Hero({ title }: { title: string }) {
  return (
    <>
      <div className="hero-icon"><PhoneIcon /></div>
      <h1>{title}</h1>
      <span className="pill">Zero cloud · Direct LAN WebRTC</span>
    </>
  );
}

/** Not paired: how to start, or why the last attempt ended. */
export function Welcome({ phase }: { phase: "instructions" | "invalid" | "closed" | "error" }) {
  return (
    <div className="card">
      <Hero title="Xade Remote Relay" />
      <p className="muted">Control your Xade sessions from this browser. Everything stays on your local network.</p>
      {phase === "invalid" && <p className="alert">That link is not valid or has expired. Start sharing again on your computer.</p>}
      {phase === "closed" && <p className="alert">Disconnected — scan the QR again.</p>}
      {phase === "error" && <p className="alert">Could not connect — scan the QR again.</p>}
      <Steps />
      <p className="muted small">
        No account, no cloud server: your phone talks straight to your computer over Wi-Fi.{" "}
        <a href="/">Get Xade Desktop</a>
      </p>
    </div>
  );
}

/** A link was scanned: connect, then confirm the code. */
export function Pairing({ phase, prepared, sas }: { phase: Phase; prepared: Prepared | null; sas: string | null }) {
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
  return (
    <div className="card">
      <Hero title="Connect to Xade" />
      {phase === "awaiting" && sas ? (
        <>
          <p className="muted">Confirm this code on Xade Desktop and click <b>Allow</b>.</p>
          <div className="sas" aria-label="Confirmation code">{sas.split("").join(" ")}</div>
          <p className="muted small">If the digits on your computer differ, click Reject there.</p>
        </>
      ) : (
        <>
          <p className="muted">Make sure this device and your computer are on the same Wi-Fi network.</p>
          <button
            className="primary big"
            disabled={!prepared}
            onClick={() => {
              if (prepared) window.open(prepared.pairUrl, "_blank");
            }}
          >
            {prepared ? "Connect to Xade" : "Preparing…"}
          </button>
          <p className="muted small">
            Your computer will then show a 4-digit code. Allow it only once this page shows the same code.
          </p>
          <p className="muted small">
            This opens a page on your computer's address to hand it the connection, then comes back here. If nothing
            happens, copy the answer below and paste it into Xade Desktop.
          </p>
          <label className="field">
            <span>Answer</span>
            <textarea readOnly rows={3} value={prepared?.packedAnswer ?? ""} onFocus={(e) => e.currentTarget.select()} />
          </label>
          <button onClick={copy} disabled={!prepared}>{copied ? "Copied" : "Copy answer"}</button>
        </>
      )}
    </div>
  );
}
