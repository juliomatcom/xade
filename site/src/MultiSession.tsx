import type { CSSProperties, ReactNode } from "react";
import { clis } from "./Clis";
import { REPO } from "./Layout";

// The three team members shown in the cards, each with an accent colour.
const opus = { ...clis.claude, handle: "#opus-1", color: "#fb923c" };
const neon = { ...clis.antigravity, handle: "#neon-1", color: "#22d3ee" };
const sol = { ...clis.codex, handle: "#gpt-sol-1", color: "#a78bfa" };
type Member = typeof opus;

function Avatar({ member, className = "size-9" }: { member: Member; className?: string }) {
  return (
    <span className={`flex shrink-0 items-center justify-center rounded-full border bg-ink ${className}`} style={{ borderColor: member.color }}>
      <img src={member.icon} alt="" width={20} height={20} loading="lazy" className="size-1/2" />
    </span>
  );
}

function Handle({ member }: { member: Member }) {
  return (
    <span className="whitespace-nowrap" style={{ color: member.color }}>
      {member.handle}
    </span>
  );
}

const panel = "rounded-xl border border-edge bg-ink/85 shadow-lg";

function PickArt() {
  return (
    <div className="w-full space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-jade-deep/60 bg-emerald-950/50 px-3 py-1.5 text-[11px]">
        <span className="font-semibold text-emerald-200">Saved team: Core Trio</span>
        <span className="text-slate-400">instructions.md · team memory</span>
      </div>
      {(
        [
          [opus, "Opus 5.5"],
          [neon, "Gemini 4 Neon"],
          [sol, "GPT-6.2-Sol"],
        ] as const
      ).map(([m, model]) => (
        <div key={m.handle} className={`${panel} flex items-center gap-3 p-2.5`}>
          <Avatar member={m} />
          <div className="min-w-0">
            <Handle member={m} />
            <p className="mt-0.5 text-slate-400">{model}</p>
          </div>
          <span className="ml-auto rounded-md border border-jade-deep bg-jade/10 px-2 py-1 text-jade">High</span>
        </div>
      ))}
    </div>
  );
}

function TalkArt() {
  return (
    <div className="w-full">
      <div className="flex justify-center gap-8">
        {[neon, opus, sol].map((m) => (
          <div key={m.handle} className={`flex flex-col items-center gap-2 ${m === opus ? "" : "opacity-40"}`}>
            <span className="rounded-full" style={m === opus ? { boxShadow: `0 0 32px -2px ${m.color}` } : undefined}>
              <Avatar member={m} className="size-14" />
            </span>
            <Handle member={m} />
          </div>
        ))}
      </div>
      <div className="mx-auto h-8 w-px" style={{ background: `linear-gradient(transparent, ${opus.color})` }} />
      <div className={`${panel} flex items-center gap-3 p-3`}>
        <span className="min-w-0 flex-1 text-slate-200">
          <span style={{ color: opus.color }}>{opus.handle}:</span> plan the checkout flow
          <span className="ml-0.5 inline-block h-4 w-px translate-y-0.5 animate-pulse bg-white motion-reduce:animate-none" />
        </span>
        <span className="rounded-lg bg-jade-deep px-3 py-1.5 text-white">Send</span>
      </div>
    </div>
  );
}

function ShareArt() {
  return (
    <div className="w-full space-y-3">
      {(
        [
          [opus, "API contract is ready: POST /checkout", ""],
          [neon, "Got it. Building the form on it.", "sm:pl-8"],
          [sol, "12 tests passed against the contract.", "sm:pl-16"],
        ] as const
      ).map(([m, text, indent]) => (
        <div key={m.handle} className={`flex items-start gap-2.5 ${indent}`}>
          <Avatar member={m} />
          <div className={`${panel} min-w-0 px-3 py-2`}>
            <Handle member={m} /> <span className="text-slate-500">broadcast</span>
            <p className="mt-0.5 text-slate-200">{text}</p>
          </div>
        </div>
      ))}
    </div>
  );
}

function ChargeArt() {
  return (
    <div className={`${panel} w-full p-3`}>
      <div className="flex items-center justify-between border-b border-edge pb-3">
        <span className="text-white">Team feed</span>
        <span className="flex items-center gap-2 rounded-lg border border-rose-500/60 bg-rose-500/15 px-3 py-1.5 text-rose-300">
          <span className="size-2 rounded-[2px] bg-rose-400" /> Stop All
        </span>
      </div>
      {(
        [
          [opus, "reviewing the diff", true],
          [neon, "editing 3 files", true],
          [sol, "done", false],
        ] as const
      ).map(([m, status, busy]) => (
        <div key={m.handle} className="flex items-center gap-3 pt-3">
          <Avatar member={m} className="size-8" />
          <Handle member={m} />
          <span className="ml-auto text-slate-400">{status}</span>
          <span className={`size-2 rounded-full ${busy ? "animate-pulse motion-reduce:animate-none" : ""}`} style={{ background: busy ? m.color : "#475569" }} />
        </div>
      ))}
    </div>
  );
}

const steps: [title: string, text: string, accent: string, art: () => ReactNode][] = [
  ["Pick or save a team", "Mix models and providers, or pick a saved team you already built. Each member keeps its handle and thinking level, plus your instructions.md and team memory.", "#10b981", PickArt],
  ["Talk to all, or one", "A message goes to everyone. Start it with #handle: to brief just one, such as a lead who plans and hands off.", "#fb923c", TalkArt],
  ["They talk to each other", "A reply is for your eyes only. What a model marks as a broadcast reaches its teammates, so plans, API contracts and test results move without you copy-pasting.", "#22d3ee", ShareArt],
  ["You stay in charge", "The Team feed shows every reply and broadcast, and each model's tab shows its tool calls and edits. Stop All halts everyone, and long model-to-model chains pause for you.", "#a78bfa", ChargeArt],
];

export default function MultiSession() {
  return (
    <section id="multi-session" aria-labelledby="multi-session-title" className="scroll-mt-24 pb-24">
      <div className="text-center">
        <p className="font-mono text-sm uppercase tracking-widest text-jade">New: Teams & Shared Memory</p>
        <h2 id="multi-session-title" className="mx-auto mt-3 max-w-3xl text-balance text-4xl font-bold tracking-tight text-white sm:text-5xl">
          A <span className="bg-gradient-to-r from-emerald-300 via-cyan-300 to-violet-400 bg-clip-text text-transparent">saved team of models</span>, ready in any repo
        </h2>
        <p className="mx-auto mt-4 max-w-2xl text-lg text-slate-400">
          Put several models on the same task in the same folder—and save the roster, your instructions.md and shared memory so the next session starts ready.
        </p>
      </div>

      <ol className="mt-12 grid gap-5 md:grid-cols-2">
        {steps.map(([title, text, accent, Art], n) => (
          <li
            key={title}
            style={{ "--accent": accent } as CSSProperties}
            className="flex min-w-0 flex-col overflow-hidden rounded-3xl border border-[color-mix(in_srgb,var(--accent)_30%,var(--color-edge))] bg-slab/60 transition duration-300 hover:-translate-y-1 hover:border-(--accent) hover:shadow-[0_26px_60px_-30px_var(--accent)] motion-reduce:hover:translate-y-0"
          >
            <div aria-hidden="true" className="flex min-h-64 items-center bg-[radial-gradient(ellipse_at_top,color-mix(in_srgb,var(--accent)_24%,transparent),transparent_75%)] p-5 font-mono text-xs sm:px-8">
              <Art />
            </div>
            <div className="flex flex-1 gap-4 border-t border-edge bg-ink/60 p-6">
              <span aria-hidden="true" className="flex size-8 shrink-0 items-center justify-center rounded-full bg-(--accent) font-mono text-sm font-bold text-ink">{n + 1}</span>
              <div>
                <h3 className="text-xl font-semibold text-white">{title}</h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-400">{text}</p>
              </div>
            </div>
          </li>
        ))}
      </ol>

      <div className="mx-auto mt-8 flex max-w-2xl flex-wrap items-center justify-center gap-x-6 gap-y-2 text-center text-sm text-slate-400">
        <span>Open with Multi or Cmd+Shift+T.</span>
        <a href="/teams/" className="font-medium text-jade underline decoration-jade/40 underline-offset-4 hover:text-emerald-300">Saved Teams →</a>
        <a href="/shared-memory/" className="font-medium text-jade underline decoration-jade/40 underline-offset-4 hover:text-emerald-300">Shared Memory →</a>
        <a href={`${REPO}/blob/main/docs/multi-session.md`} rel="noopener" className="underline underline-offset-4 hover:text-white">Multi-Session guide</a>
      </div>
    </section>
  );
}
