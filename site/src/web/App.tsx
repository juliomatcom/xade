import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { ChatView } from "./ChatView.tsx";
import { unpackOffer } from "./codec.ts";
import type { Offer } from "./codec.ts";
import { href } from "../i18n";
import { useT } from "./useT.ts";
import { Providers } from "./Providers.tsx";
import { ChatsIcon, Pairing, Welcome } from "./ConnectView.tsx";
import type { Phase } from "./ConnectView.tsx";
import { Link, prepare } from "./rtc.ts";
import type { Prepared } from "./rtc.ts";
import { Sidebar } from "./Sidebar.tsx";
import { WaveGrid } from "./WaveGrid.tsx";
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
  const [state, dispatch] = useReducer(
    (s: State, a: HostMsg | { type: "clear_notice" }): State => (a.type === "clear_notice" ? { ...s, notice: null } : reduce(s, a)),
    initialState as State,
  );
  const [menu, setMenu] = useState(false);
  const [collapsed, setCollapsed] = useState(false);
  const [more, setMore] = useState(false);
  // The session just asked for, until its snapshot arrives.
  const [picked, setPicked] = useState<string | null>(null);
  const [stalled, setStalled] = useState(false);
  const t = useT();
  const link = useRef<Link | null>(null);
  const started = useRef(false);

  const send = useCallback((m: ClientMsg) => {
    if (!link.current) console.warn("remote: no link");
    link.current?.send(m);
  }, []);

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

  // Closing, reloading or leaving the page drops the link and every open session: always warn.
  const leaving = useRef(false);
  useEffect(() => {
    if (!connected) return;
    const warn = (e: BeforeUnloadEvent) => {
      if (leaving.current) return;
      e.preventDefault();
      e.returnValue = t("leave_warning");
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [connected, t]);
  const confirmLeave = (e: { preventDefault(): void }) => {
    if (!connected) return;
    if (window.confirm(t("leave_warning"))) leaving.current = true;
    else e.preventDefault();
  };

  // Keep the phone screen awake while connected so mobile OSes don't suspend WebRTC or drop 5G.
  useEffect(() => {
    if (!connected) return;
    const wl = (navigator as Navigator & { wakeLock?: { request(t: "screen"): Promise<{ release(): Promise<void> }> } })
      .wakeLock;
    if (!wl) return;
    let active = true;
    let sentinel: { release(): Promise<void> } | null = null;
    const acquire = () => {
      if (!active || document.visibilityState !== "visible") return;
      wl.request("screen")
        .then((s) => {
          if (!active) {
            s.release().catch(() => {});
          } else {
            sentinel = s;
          }
        })
        .catch(() => {});
    };
    acquire();
    const onVis = () => {
      if (document.visibilityState === "visible") acquire();
    };
    document.addEventListener("visibilitychange", onVis);
    return () => {
      active = false;
      document.removeEventListener("visibilitychange", onVis);
      sentinel?.release().catch(() => {});
    };
  }, [connected]);

  const pick = (s: RemoteSessionSummary) => {
    send({ type: "subscribe", id: s.id, kind: s.kind });
    dispatch({ type: "clear_notice" });
    setPicked(s.id);
    setStalled(false);
    setMenu(false);
  };
  const disconnect = () => {
    setMore(false);
    link.current?.close();
    setPhase("closed");
  };

  const opened = state.opened;
  const waiting = picked !== null && opened?.id !== picked;
  useEffect(() => {
    if (!waiting) return;
    const timer = setTimeout(() => setStalled(true), 15000);
    return () => clearTimeout(timer);
  }, [waiting, picked]);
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
    main = waiting ? (
      <div className="card plain">
        {!(state.notice || stalled) && <span className="spinner" role="status" aria-label={t("loading_session")} />}
        <p className={state.notice || stalled ? "alert" : "muted"}>
          {state.notice || stalled ? state.notice || t("open_failed") : t("loading_session")}
        </p>
      </div>
    ) : opened ? (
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
        <div className="top-left">
          <button
            className="icon"
            onClick={() => {
              setMenu((v) => !v);
              setCollapsed((v) => !v);
            }}
            aria-label={t("sessions_aria")}
            title={t("sessions_aria")}
          >
            <ChatsIcon />
          </button>
          <a href={href("/")} className="brand" onClick={confirmLeave}>
            <img src="/favicon.svg" width={22} height={22} alt="Xade Code" />
            <span>Xade Code</span>
            <span className="badge brand-badge">Remote</span>
          </a>

        </div>
        <span className={`conn${connected ? " on" : ""}`}>
          <span className={`dot ${connected ? "running" : paired ? "approval" : "idle"}`} /> {label}
        </span>
        <div className="more">
          <button className="icon" onClick={() => setMore((v) => !v)} aria-label={t("menu_aria")} aria-haspopup="menu" aria-expanded={more}>
            <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden="true">
              <path d="M4 7h16M4 12h16M4 17h16" />
            </svg>
          </button>
          {more && (
            <>
              <div className="scrim-menu" onClick={() => setMore(false)} />
              <div className="dropdown" role="menu">
                <a
                  role="menuitem"
                  href={href("/")}
                  onClick={(e) => {
                    confirmLeave(e);
                    setMore(false);
                  }}
                >
                  xadecode.com
                </a>
                {connected && (
                  <button role="menuitem" className="danger" onClick={disconnect}>{t("disconnect")}</button>
                )}
              </div>
            </>
          )}
        </div>
      </header>
      <div className="body">
        {!(connected && opened) && <WaveGrid />}
        <Sidebar
          sessions={state.sessions}
          activeId={opened?.id ?? null}
          open={menu}
          collapsed={collapsed}
          connected={connected}
          onPick={pick}
          onClose={() => setMenu(false)}
        />
        <main className={`work${connected && opened ? "" : " grid-bg"}`}>{main}</main>
      </div>
    </div>
  );
}
