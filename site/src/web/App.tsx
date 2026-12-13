import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { ChatView } from "./ChatView.tsx";
import { unpackOffer } from "./codec.ts";
import type { Offer } from "./codec.ts";
import { href } from "../i18n";
import { useT } from "./useT.ts";
import { Providers } from "./Providers.tsx";
import { ChatsIcon, Pairing, Reconnect, Welcome } from "./ConnectView.tsx";
import type { Phase } from "./ConnectView.tsx";
import { ReconnectLoop } from "./reconnect.ts";
import type { ReconnectSnapshot } from "./reconnect.ts";
import { inspectReconnectStats, Link, prepare } from "./rtc.ts";
import type { IceCreds, Prepared } from "./rtc.ts";
import { Sidebar } from "./Sidebar.tsx";
import { WaveGrid } from "./WaveGrid.tsx";
import { initialState, reduce } from "./store.ts";
import type { State } from "./store.ts";
import type { ClientMsg, HostMsg, RemoteSessionSummary, SessionKind } from "./types.ts";

const SAVED_KEY = "xade_remote_session";

interface SavedSession {
  packedOffer: string;
  reconnectToken: string;
  iceUfrag?: string;
  icePwd?: string;
  lastSession?: { id: string; kind: SessionKind };
}

function loadSaved(): SavedSession | null {
  try {
    const raw = localStorage.getItem(SAVED_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<SavedSession>;
    if (typeof parsed.packedOffer !== "string" || typeof parsed.reconnectToken !== "string") return null;
    return {
      packedOffer: parsed.packedOffer,
      reconnectToken: parsed.reconnectToken,
      iceUfrag: typeof parsed.iceUfrag === "string" ? parsed.iceUfrag : undefined,
      icePwd: typeof parsed.icePwd === "string" ? parsed.icePwd : undefined,
      lastSession: parsed.lastSession,
    };
  } catch {
    return null;
  }
}

function saveSession(s: SavedSession): void {
  try {
    localStorage.setItem(SAVED_KEY, JSON.stringify(s));
  } catch {
    // Private browsing or full storage: reconnect still works until tab reload.
  }
}

function clearSaved(): void {
  try {
    localStorage.removeItem(SAVED_KEY);
  } catch {
    // Ignore storage errors.
  }
}

function readOffer(): { packed: string; offer: Offer } | null | "none" {
  const h = location.hash.replace(/^#/, "");
  if (!h) return "none";
  try {
    return { packed: h, offer: unpackOffer(h) };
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
  const [reconnectSnap, setReconnectSnap] = useState<ReconnectSnapshot>({
    status: "retrying",
    attempt: 0,
    noReplyStreak: 0,
    refusedStreak: 0,
    hint: "none",
    lastDetail: null,
  });
  const t = useT();
  const link = useRef<Link | null>(null);
  const reconnectLoopRef = useRef<ReconnectLoop | null>(null);
  const started = useRef(false);
  const certPersistedRef = useRef(false);
  const iceCredsRef = useRef<IceCreds | null>(null);
  const packedOfferRef = useRef<string | null>(null);
  const reconnectTokenRef = useRef<string | null>(null);
  const lastSessionRef = useRef<{ id: string; kind: SessionKind } | null>(null);
  const pendingResubscribeRef = useRef<{ id: string; kind: SessionKind } | null>(null);

  const send = useCallback((m: ClientMsg) => {
    if (!link.current) console.warn("remote: no link");
    link.current?.send(m);
  }, []);

  /// A `hello` on a link that resumed in place (the desktop kept the paused connection) clears the
  /// desktop's subscription like a new link does, so the open chat is re-subscribed from the
  /// `sessions` list that follows it.
  const resubscribeAfter = useCallback((m: HostMsg) => {
    if (m.type === "hello" && lastSessionRef.current) pendingResubscribeRef.current = lastSessionRef.current;
    if (m.type === "sessions" && pendingResubscribeRef.current) {
      const target = pendingResubscribeRef.current;
      pendingResubscribeRef.current = null;
      if (m.items.some((s) => s.id === target.id && s.kind === target.kind)) {
        link.current?.send({ type: "subscribe", id: target.id, kind: target.kind });
        setPicked(target.id);
        setStalled(false);
      } else {
        setPicked(null);
      }
    }
  }, []);

  const startReconnect = useCallback((saved: SavedSession) => {
    let offer: Offer;
    try {
      offer = unpackOffer(saved.packedOffer);
    } catch {
      clearSaved();
      setPhase("instructions");
      return;
    }
    packedOfferRef.current = saved.packedOffer;
    reconnectTokenRef.current = saved.reconnectToken;
    lastSessionRef.current = saved.lastSession ?? null;
    pendingResubscribeRef.current = saved.lastSession ?? null;
    reconnectLoopRef.current?.stop();
    reconnectLoopRef.current = null;
    link.current?.close();
    link.current = null;
    setPrepared(null);
    setPhase("reconnect");

    const loop = new ReconnectLoop({
      initialHidden: typeof document !== "undefined" && document.visibilityState === "hidden",
      onState: (snap) => setReconnectSnap(snap),
      startAttempt: async (id) => {
        const latest = loadSaved() ?? saved;
        const savedCreds =
          latest.iceUfrag && latest.icePwd ? { ufrag: latest.iceUfrag, pwd: latest.icePwd } : undefined;
        let p: Prepared;
        try {
          p = await prepare(offer, latest.reconnectToken, savedCreds);
        } catch {
          return "failed";
        }
        if (!loop.isCurrent(id)) {
          p.dc.close();
          p.pc.close();
          return "failed";
        }
        certPersistedRef.current = p.certPersisted;
        iceCredsRef.current = { ufrag: p.iceUfrag, pwd: p.icePwd };
        setPrepared(p);
        let gotHello = false;
        const attemptLink = new Link(
          p,
          {
            onOpen: () => {
              if (!loop.isCurrent(id)) return;
              // Retrying stops on the desktop's hello, not on the channel opening.
              loop.markOpen(id);
            },
            onMessage: (m: HostMsg) => {
              if (!loop.isCurrent(id)) return;
              if (m.type === "hello") {
                gotHello = true;
                loop.markConnected(id);
                setPhase("ready");
                if (m.reconnect_token && packedOfferRef.current && certPersistedRef.current) {
                  reconnectTokenRef.current = m.reconnect_token;
                  saveSession({
                    packedOffer: packedOfferRef.current,
                    reconnectToken: m.reconnect_token,
                    iceUfrag: iceCredsRef.current?.ufrag,
                    icePwd: iceCredsRef.current?.pwd,
                    lastSession: lastSessionRef.current ?? undefined,
                  });
                }
              }
              resubscribeAfter(m);
              dispatch(m);
            },
            onHostDisconnect: () => {
              if (!loop.isCurrent(id)) return;
              loop.stop();
              clearSaved();
              reconnectTokenRef.current = null;
              setPhase("closed");
            },
            onClose: () => {
              if (!loop.isCurrent(id)) return;
              // Before hello the attempt never became the session: the same loop retries it.
              if (!gotHello) {
                loop.markClosed(id);
                return;
              }
              const current = loadSaved();
              if (current) startReconnect(current);
              else setPhase("closed");
            },
          },
          { openTimeoutMs: null },
        );
        link.current = attemptLink;
        if (!p.autoDialing) return "tap_only";
        return {
          close: () => {
            attemptLink.close();
            if (link.current === attemptLink) link.current = null;
          },
          inspect: () => inspectReconnectStats(p.pc),
        };
      },
    });
    reconnectLoopRef.current = loop;
    loop.start();
  }, [resubscribeAfter]);

  // Pause reconnect retries while hidden; reset backoff and retry immediately on visible / online / network change.
  useEffect(() => {
    if (phase !== "reconnect") return;
    const onVis = () => {
      reconnectLoopRef.current?.setHidden(document.visibilityState === "hidden");
    };
    const onWake = () => {
      reconnectLoopRef.current?.onNetworkWake();
    };
    document.addEventListener("visibilitychange", onVis);
    window.addEventListener("online", onWake);
    const conn = (navigator as Navigator & { connection?: EventTarget }).connection;
    conn?.addEventListener?.("change", onWake);
    return () => {
      document.removeEventListener("visibilitychange", onVis);
      window.removeEventListener("online", onWake);
      conn?.removeEventListener?.("change", onWake);
    };
  }, [phase]);

  useEffect(() => () => reconnectLoopRef.current?.stop(), []);

  useEffect(() => {
    if (started.current) return;
    started.current = true;
    const scanned = readOffer();
    // The offer holds the pairing token: keep it out of history and synced tabs.
    if (scanned !== "none") history.replaceState(null, "", location.pathname);
    if (scanned === "none") {
      const saved = loadSaved();
      if (saved) startReconnect(saved);
      return;
    }
    if (scanned === null) {
      setPhase("invalid");
      return;
    }
    clearSaved();
    packedOfferRef.current = scanned.packed;
    reconnectTokenRef.current = null;
    lastSessionRef.current = null;
    pendingResubscribeRef.current = null;
    setPhase("preparing");
    prepare(scanned.offer).then(
      (p) => {
        certPersistedRef.current = p.certPersisted;
        iceCredsRef.current = { ufrag: p.iceUfrag, pwd: p.icePwd };
        setPrepared(p);
        setPhase("ready");
        link.current = new Link(p, {
          onOpen: () => setPhase("awaiting"),
          onMessage: (m: HostMsg) => {
            if (m.type === "hello" && m.reconnect_token && packedOfferRef.current && certPersistedRef.current) {
              reconnectTokenRef.current = m.reconnect_token;
              saveSession({
                packedOffer: packedOfferRef.current,
                reconnectToken: m.reconnect_token,
                iceUfrag: iceCredsRef.current?.ufrag,
                icePwd: iceCredsRef.current?.pwd,
                lastSession: lastSessionRef.current ?? undefined,
              });
            }
            resubscribeAfter(m);
            dispatch(m);
          },
          onHostDisconnect: () => {
            clearSaved();
            reconnectTokenRef.current = null;
            setPhase("closed");
          },
          onClose: () => {
            const saved = loadSaved();
            if (saved) startReconnect(saved);
            else setPhase("closed");
          },
        });
      },
      () => setPhase("error"),
    );
  }, [startReconnect, resubscribeAfter]);

  const connected = state.hello && phase !== "closed" && phase !== "error" && phase !== "reconnect";
  // Pairing and reconnecting need the page in front too: a screen that turns off mid-attempt
  // backgrounds the browser and stalls it.
  const keepAwake =
    connected || phase === "preparing" || phase === "ready" || phase === "awaiting" || phase === "reconnect";

  // Leaving or reloading closes the active link; warn before navigating away.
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

  // Keep the phone screen awake while connected or connecting so mobile OSes don't suspend WebRTC.
  useEffect(() => {
    if (!keepAwake) return;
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
  }, [keepAwake]);

  const pick = (s: RemoteSessionSummary) => {
    send({ type: "subscribe", id: s.id, kind: s.kind });
    dispatch({ type: "clear_notice" });
    setPicked(s.id);
    setStalled(false);
    setMenu(false);
    lastSessionRef.current = { id: s.id, kind: s.kind };
    if (packedOfferRef.current && reconnectTokenRef.current && certPersistedRef.current) {
      saveSession({
        packedOffer: packedOfferRef.current,
        reconnectToken: reconnectTokenRef.current,
        iceUfrag: iceCredsRef.current?.ufrag,
        icePwd: iceCredsRef.current?.pwd,
        lastSession: { id: s.id, kind: s.kind },
      });
    }
  };
  const disconnect = () => {
    setMore(false);
    reconnectLoopRef.current?.stop();
    reconnectLoopRef.current = null;
    clearSaved();
    reconnectTokenRef.current = null;
    const current = link.current;
    link.current = null;
    current?.send({ type: "disconnect" });
    // Let the disconnect frame flush before tearing down SCTP.
    setTimeout(() => current?.close(), 80);
    setPhase("closed");
  };
  const forget = () => {
    reconnectLoopRef.current?.stop();
    reconnectLoopRef.current = null;
    clearSaved();
    reconnectTokenRef.current = null;
    packedOfferRef.current = null;
    lastSessionRef.current = null;
    pendingResubscribeRef.current = null;
    link.current?.close();
    link.current = null;
    setPrepared(null);
    setPhase("instructions");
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
    : phase === "reconnect"
      ? t("status_reconnecting")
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
  } else if (phase === "reconnect") {
    main = (
      <Reconnect
        prepared={prepared}
        snapshot={reconnectSnap}
        onStop={() => reconnectLoopRef.current?.stop()}
        onRetry={() => {
          if (reconnectLoopRef.current) {
            reconnectLoopRef.current.start();
          } else {
            const current = loadSaved();
            if (current) startReconnect(current);
          }
        }}
        onForget={forget}
      />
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
          <span className={`dot ${connected ? "running" : paired || phase === "reconnect" ? "approval" : "idle"}`} /> {label}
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
