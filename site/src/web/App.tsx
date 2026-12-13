import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { ChatView } from "./ChatView.tsx";
import { unpackOffer } from "./codec.ts";
import type { Offer } from "./codec.ts";
import { href } from "../i18n";
import { useT } from "./useT.ts";
import { Providers } from "./Providers.tsx";
import { Pairing, Welcome } from "./ConnectView.tsx";
import type { Phase } from "./ConnectView.tsx";
import { Link, prepare } from "./rtc.ts";
import type { Prepared } from "./rtc.ts";
import { Sidebar } from "./Sidebar.tsx";
import { initialState, reduce } from "./store.ts";
import type { State } from "./store.ts";
import type { ClientMsg, HostMsg, RemoteSessionSummary } from "./types.ts";

function readOffer(): Offer | null | "none" {
  const h = location.hash.replace(/^#/, "");
  if (!h) return "none";
  try {
    return unpackOffer(h);
  } catch {
    return null;
  }
}

export default function App() {
  const [phase, setPhase] = useState<Phase>("instructions");
  const [prepared, setPrepared] = useState<Prepared | null>(null);
  const [state, dispatch] = useReducer(reduce, initialState as State);
  const [menu, setMenu] = useState(false);
  const t = useT();
  const link = useRef<Link | null>(null);
  const started = useRef(false);

  const send = useCallback((m: ClientMsg) => link.current?.send(m), []);

  useEffect(() => {
    if (started.current) return;
    started.current = true;
    const offer = readOffer();
    // The offer holds the pairing token: keep it out of history and synced tabs.
    if (offer !== "none") history.replaceState(null, "", location.pathname);
    if (offer === "none") return;
    if (offer === null) {
      setPhase("invalid");
      return;
    }
    setPhase("preparing");
    prepare(offer).then(
      (p) => {
        setPrepared(p);
        setPhase("ready");
        link.current = new Link(p, {
          onOpen: () => setPhase("awaiting"),
          onMessage: (m: HostMsg) => dispatch(m),
          onClose: () => setPhase("closed"),
        });
      },
      () => setPhase("error"),
    );
  }, []);

  const connected = state.hello && phase !== "closed" && phase !== "error";
  const pick = (s: RemoteSessionSummary) => {
    send({ type: "subscribe", id: s.id, kind: s.kind });
    setMenu(false);
  };
  const disconnect = () => {
    link.current?.close();
    setPhase("closed");
  };

  const opened = state.opened;
  const paired = phase === "preparing" || phase === "ready" || phase === "awaiting";
  const label = connected
    ? t("status_connected")
    : phase === "awaiting"
      ? t("status_confirm")
      : paired
        ? t("status_pairing")
        : t("status_not_connected");

  let main;
  if (connected) {
    main = opened ? (
      <ChatView summary={state.sessions.find((s) => s.id === opened.id)} opened={opened} send={send} />
    ) : (
      <div className="card plain">
        <Providers caption={t("select_session")} />
      </div>
    );
  } else if (paired) {
    main = <Pairing phase={phase} prepared={prepared} sas={prepared?.sas ?? null} />;
  } else {
    main = <Welcome phase={phase as "instructions" | "invalid" | "closed" | "error"} />;
  }

  return (
    <div className="app">
      <header className="topbar">
        <button className="icon menu-btn" onClick={() => setMenu(true)} aria-label={t("sessions_aria")}>☰</button>
        <a href={href("/")} className="brand">
          <img src="/favicon.svg" width={22} height={22} alt="Xade" />
          <span>Xade</span>
          <span className="badge brand-badge">Remote</span>
        </a>
        <span className="spacer" />
        <span className={`conn${connected ? " on" : ""}`}>
          <span className={`dot ${connected ? "running" : paired ? "approval" : "idle"}`} /> {label}
        </span>
        {connected && <button onClick={disconnect}>{t("disconnect")}</button>}
        <a href={href("/")} className="home-link">xade.pro</a>
      </header>
      <div className="body">
        <Sidebar
          sessions={state.sessions}
          activeId={opened?.id ?? null}
          open={menu}
          connected={connected}
          onPick={pick}
          onClose={() => setMenu(false)}
        />
        <main className={`work${connected && opened ? "" : " grid-bg"}`}>{main}</main>
      </div>
    </div>
  );
}
