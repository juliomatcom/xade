import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { ChatView } from "./ChatView.tsx";
import { unpackOffer } from "./codec.ts";
import type { Offer } from "./codec.ts";
import { ConnectView, Instructions } from "./ConnectView.tsx";
import type { Phase } from "./ConnectView.tsx";
import { Link, prepare } from "./rtc.ts";
import type { Prepared } from "./rtc.ts";
import { Sidebar } from "./Sidebar.tsx";
import { initialState, reduce } from "./store.ts";
import type { State } from "./store.ts";
import type { ClientMsg, HostMsg, RemoteSessionSummary } from "./types.ts";
import "./styles.css";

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

  const connected = state.hello;
  const pick = (s: RemoteSessionSummary) => {
    send({ type: "subscribe", id: s.id, kind: s.kind });
    setMenu(false);
  };
  const disconnect = () => {
    link.current?.close();
    setPhase("closed");
  };

  if (phase === "instructions" || phase === "invalid") return <Instructions invalid={phase === "invalid"} />;
  if (!connected || phase === "closed" || phase === "error") {
    return <ConnectView phase={phase} prepared={prepared} sas={prepared?.sas ?? null} />;
  }
  const opened = state.opened;
  return (
    <div className="shell">
      <Sidebar sessions={state.sessions} activeId={opened?.id ?? null} open={menu} onPick={pick} onClose={() => setMenu(false)} />
      {opened ? (
        <ChatView
          summary={state.sessions.find((s) => s.id === opened.id)}
          opened={opened}
          send={send}
          onDisconnect={disconnect}
          onMenu={() => setMenu(true)}
        />
      ) : (
        <section className="chat empty">
          <header className="chat-head">
            <button className="icon menu-btn" onClick={() => setMenu(true)} aria-label="Sessions">☰</button>
            <b>Xade Remote</b>
            <button onClick={disconnect}>Disconnect</button>
          </header>
          <p className="muted pad">Pick a session to start.</p>
        </section>
      )}
    </div>
  );
}
