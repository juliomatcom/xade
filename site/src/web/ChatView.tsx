import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { CodeBlock, Markdown } from "./Markdown.tsx";
import { Dot } from "./Sidebar.tsx";
import type { Opened, Thread } from "./store.ts";
import type { ClientMsg, RemoteMessage, RemotePermission, RemoteSessionSummary } from "./types.ts";

function ToolCard({ call, result }: { call: RemoteMessage; result?: RemoteMessage }) {
  const [open, setOpen] = useState(false);
  return (
    <div className={`tool${result?.is_error ? " tool-error" : ""}`}>
      <button className="tool-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className="chev">{open ? "▾" : "▸"}</span>
        <span className="tool-name">{call.tool_name ?? "tool"}</span>
        <span className="muted small">{result ? (result.is_error ? "failed" : "done") : "running"}</span>
      </button>
      {open && (
        <div className="tool-body">
          {call.tool_payload && <CodeBlock lang="json" text={call.tool_payload} />}
          {result?.text && <CodeBlock lang="" text={result.text} />}
        </div>
      )}
    </div>
  );
}

function Transcript({ thread, showSender }: { thread: Thread; showSender: boolean }) {
  const items = useMemo(() => {
    const results = new Map<string, RemoteMessage>();
    for (const m of thread.messages) if (m.role === "tool_result" && m.tool_use_id) results.set(m.tool_use_id, m);
    return thread.messages.filter((m) => m.role !== "tool_result" || !m.tool_use_id || !thread.messages.some((c) => c.role === "tool_call" && c.tool_use_id === m.tool_use_id)).map((m) => ({ m, result: m.tool_use_id ? results.get(m.tool_use_id) : undefined }));
  }, [thread.messages]);
  return (
    <>
      {items.map(({ m, result }) => {
        if (m.role === "tool_call") return <ToolCard key={m.id} call={m} result={result} />;
        if (m.role === "tool_result") return <ToolCard key={m.id} call={{ ...m, tool_name: "result" }} />;
        return (
          <div key={m.id} className={`msg ${m.role}`}>
            {showSender && m.sender_handle && <div className="sender">#{m.sender_handle}</div>}
            {m.role === "assistant" ? <Markdown text={m.text} /> : <p className="plain">{m.text}</p>}
          </div>
        );
      })}
      {thread.liveText && (
        <div className="msg assistant">
          <Markdown text={thread.liveText} />
        </div>
      )}
      {thread.liveThinking !== null && !thread.liveText && <div className="thinking">Thinking…</div>}
    </>
  );
}

function PermissionBanner({ p, send }: { p: RemotePermission; send(m: ClientMsg): void }) {
  const answer = (allow: boolean, enable_auto: boolean) =>
    send({ type: "respond_permission", session_id: p.session_id, request_id: p.request_id, allow, enable_auto });
  return (
    <div className="perm">
      <div>
        <b>{p.tool_name}</b> wants permission
        <div className="muted small perm-sum">{p.summary}</div>
      </div>
      <div className="perm-actions">
        <button className="primary" onClick={() => answer(true, false)}>Approve</button>
        <button onClick={() => answer(true, true)}>Approve &amp; Enable Auto</button>
        <button className="danger" onClick={() => answer(false, false)}>Deny</button>
      </div>
    </div>
  );
}

export function ChatView(props: {
  summary: RemoteSessionSummary | undefined;
  opened: Opened;
  send(m: ClientMsg): void;
  onDisconnect(): void;
  onMenu(): void;
}) {
  const { opened, summary, send } = props;
  const isMulti = opened.kind === "multi";
  const memberIds = Object.keys(opened.members);
  const [tab, setTab] = useState<string>("team");
  const activeTab = isMulti && tab !== "team" && opened.members[tab] ? tab : "team";
  const thread = isMulti && activeTab !== "team" ? opened.members[activeTab].thread : opened.thread;
  // The thread is live; the list only refreshes in batches.
  const status = !isMulti || activeTab !== "team" ? thread.status : (summary?.status ?? thread.status);
  const running = status === "streaming" || status === "starting";
  const perms = isMulti ? memberIds.flatMap((id) => opened.members[id].thread.permissions) : opened.thread.permissions;
  const memberAlert = memberIds.some((id) => opened.members[id].thread.status === "needs_approval" || opened.members[id].thread.permissions.length > 0);

  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  });
  useEffect(() => {
    stick.current = true;
  }, [opened.id, activeTab]);

  const [text, setText] = useState("");
  const area = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const el = area.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
  }, [text]);

  const submit = () => {
    const t = text.trim();
    if (!t) return;
    send({ type: "send", id: opened.id, kind: opened.kind, text: t, steer: !isMulti && running });
    setText("");
    stick.current = true;
  };

  return (
    <section className="chat">
      <header className="chat-head">
        <button className="icon menu-btn" onClick={props.onMenu} aria-label="Sessions">☰</button>
        <div className="chat-title">
          <b>{summary?.title || "Session"}</b>
          <span className="muted small">{summary?.workspace}</span>
        </div>
        <span className="badge status"><Dot status={status} /> {status.replace("_", " ")}</span>
        <button onClick={props.onDisconnect}>Disconnect</button>
      </header>

      {isMulti && (
        <nav className="tabs">
          <button className={activeTab === "team" ? "tab on" : "tab"} onClick={() => setTab("team")}>
            Team {memberAlert && <span className="badge warn-badge">!</span>}
          </button>
          {memberIds.map((id) => (
            <button key={id} className={activeTab === id ? "tab on" : "tab"} onClick={() => setTab(id)}>
              <Dot status={opened.members[id].thread.status} /> #{opened.members[id].handle}
            </button>
          ))}
        </nav>
      )}

      {opened.paused !== null && (
        <div className="banner">
          <span>Broadcasts paused after {opened.paused} hops.</span>
          <button onClick={() => send({ type: "resume_broadcasts", multi_id: opened.id })}>Resume broadcasts</button>
        </div>
      )}
      {opened.error && <div className="banner error-banner">{opened.error}</div>}

      <div
        className="transcript"
        ref={scroller}
        onScroll={(e) => {
          const el = e.currentTarget;
          stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
        }}
      >
        {isMulti && activeTab === "team" ? (
          opened.teamMessages.map((m) => (
            <div key={m.id} className="msg team">
              <div className="sender">
                {m.sender_handle ? `#${m.sender_handle}` : "You"}
                {m.targets.length > 0 && <span className="muted"> → {m.targets.map((t) => `#${t}`).join(" ")}</span>}
              </div>
              <p className="plain">{m.text}</p>
            </div>
          ))
        ) : (
          <Transcript thread={thread} showSender={false} />
        )}
      </div>

      {perms.map((p) => (
        <PermissionBanner key={p.request_id} p={p} send={send} />
      ))}

      <form
        className="composer"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <textarea
          ref={area}
          rows={1}
          value={text}
          placeholder={isMulti ? "Message the team (@handle to target)" : "Message"}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing && matchMedia("(hover: hover)").matches) {
              e.preventDefault();
              submit();
            }
          }}
        />
        {running && (
          <button type="button" className="danger" onClick={() => send({ type: "interrupt", id: opened.id, kind: opened.kind })}>
            Stop
          </button>
        )}
        <button type="submit" className="primary" disabled={!text.trim()}>Send</button>
      </form>
    </section>
  );
}
