import { useState } from "react";
import type { Prepared } from "./rtc.ts";

export type Phase = "instructions" | "invalid" | "preparing" | "ready" | "awaiting" | "closed" | "error";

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

export function Instructions({ invalid }: { invalid: boolean }) {
  return (
    <main className="card">
      <h1>Xade Remote</h1>
      <p className="muted">Control your Xade sessions from this browser. Everything stays on your local network.</p>
      {invalid && <p className="warn">That link is not valid or has expired. Start sharing again on your computer.</p>}
      <Steps />
      <p className="muted small">No account, no cloud server: your phone talks straight to your computer over Wi-Fi.</p>
    </main>
  );
}

export function ConnectView({ phase, prepared, sas }: { phase: Phase; prepared: Prepared | null; sas: string | null }) {
  const [copied, setCopied] = useState(false);
  if (phase === "closed" || phase === "error") {
    return (
      <main className="card">
        <h1>Xade Remote</h1>
        <p className="warn">{phase === "error" ? "Could not connect." : "Disconnected"} — scan the QR again.</p>
        <Steps />
      </main>
    );
  }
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
    <main className="card">
      <h1>Connect to Xade</h1>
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
    </main>
  );
}
