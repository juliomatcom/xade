import { useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from "react";
import { clis } from "./Clis";
import { REPO } from "./Layout";
import { href } from "./i18n";

// The three team members shown in the cards, in tones of jade.
const opus = { ...clis.claude, handle: "#opus-1", color: "#6ee7b7" };
const neon = { ...clis.antigravity, handle: "#neon-1", color: "#34d399" };
const sol = { ...clis.codex, handle: "#gpt-sol-1", color: "#10b981" };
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
        <span className="font-semibold text-emerald-200">Team: Core Trio</span>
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
  ["Pick or save a team", "Mix models and providers, or pick a saved team you already built. Each member keeps its handle and thinking level, plus your instructions.md and team memory.", "#34d399", PickArt],
  ["Talk to all, or one", "A message goes to everyone. Start it with #handle: to brief just one, such as a lead who plans and hands off.", "#10b981", TalkArt],
  ["They talk to each other", "A reply is for your eyes only. What a model marks as a broadcast reaches its teammates, so plans, API contracts and test results move without you copy-pasting.", "#059669", ShareArt],
  ["You stay in charge", "The Team feed shows every reply and broadcast, and each model's tab shows its tool calls and edits. Stop All halts everyone, and long model-to-model chains pause for you.", "#047857", ChargeArt],
];

export default function MultiSession() {
  const trackRef = useRef<HTMLOListElement>(null);
  const cardRefs = useRef<(HTMLLIElement | null)[]>([]);
  const [active, setActive] = useState(0);

  const scrollTo = (index: number) => {
    const clamped = Math.max(0, Math.min(steps.length - 1, index));
    const track = trackRef.current;
    const card = cardRefs.current[clamped];
    if (!track || !card) return;
    const reduced = typeof window !== "undefined" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    track.scrollTo({
      left: card.offsetLeft - track.offsetLeft,
      behavior: reduced ? "auto" : "smooth",
    });
    setActive(clamped);
  };

  const handleScroll = () => {
    const track = trackRef.current;
    if (!track) return;
    // If scrolled all the way to the right end, highlight the last card.
    if (track.scrollLeft + track.clientWidth >= track.scrollWidth - 8) {
      setActive(steps.length - 1);
      return;
    }
    let closest = 0;
    let best = Infinity;
    for (let i = 0; i < steps.length; i++) {
      const card = cardRefs.current[i];
      if (!card) continue;
      const dist = Math.abs(card.offsetLeft - track.offsetLeft - track.scrollLeft);
      if (dist < best) {
        best = dist;
        closest = i;
      }
    }
    setActive(closest);
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "ArrowRight") {
      e.preventDefault();
      scrollTo(active + 1);
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      scrollTo(active - 1);
    }
  };

  return (
    <section id="multi-session" aria-labelledby="multi-session-title" className="scroll-mt-24 pb-24">
      <div className="text-center">
        <p className="font-mono text-sm uppercase tracking-widest text-jade">New: Teams & Shared Memory</p>
        <h2 id="multi-session-title" className="mx-auto mt-3 max-w-3xl text-balance text-4xl font-bold tracking-tight text-white sm:text-5xl">
          A <span className="bg-gradient-to-r from-emerald-300 to-jade-deep bg-clip-text text-transparent">team of models</span>, ready in any repo
        </h2>
        <p className="mx-auto mt-4 max-w-2xl text-lg text-slate-400">
          Put several models on the same task in the same folder—and save the roster, your instructions.md and shared memory so the next session starts ready.
        </p>
      </div>

      <div
        role="region"
        aria-roledescription="carousel"
        aria-label="How agent teams work"
        tabIndex={0}
        onKeyDown={handleKeyDown}
        className="relative mt-12 outline-none focus-visible:ring-1 focus-visible:ring-jade/60 focus-visible:rounded-3xl"
      >
        <ol
          ref={trackRef}
          onScroll={handleScroll}
          className="flex snap-x snap-mandatory gap-5 overflow-x-auto scroll-smooth py-2 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        >
          {steps.map(([title, text, accent, Art], n) => (
            <li
              key={title}
              ref={(el) => {
                cardRefs.current[n] = el;
              }}
              style={{ "--accent": accent } as CSSProperties}
              className="flex w-[90%] shrink-0 snap-start flex-col overflow-hidden rounded-3xl border border-[color-mix(in_srgb,var(--accent)_30%,var(--color-edge))] bg-slab/60 transition duration-300 hover:-translate-y-1 hover:border-(--accent) hover:shadow-[0_26px_60px_-30px_var(--accent)] motion-reduce:hover:translate-y-0 sm:w-[76%] md:w-[calc(50%-0.625rem)] lg:w-[46%]"
            >
              <div aria-hidden="true" className="flex min-h-64 items-center bg-[radial-gradient(ellipse_at_top,color-mix(in_srgb,var(--accent)_24%,transparent),transparent_75%)] p-4 font-mono text-xs sm:px-8 sm:py-5">
                <Art />
              </div>
              <div className="flex flex-1 gap-3.5 border-t border-edge bg-ink/60 p-4 sm:gap-4 sm:p-6">
                <span aria-hidden="true" className="flex size-8 shrink-0 items-center justify-center rounded-full bg-(--accent) font-mono text-sm font-bold text-ink">{n + 1}</span>
                <div>
                  <h3 className="text-xl font-semibold text-white">{title}</h3>
                  <p className="mt-2 text-sm leading-relaxed text-slate-400">{text}</p>
                </div>
              </div>
            </li>
          ))}
        </ol>

        <div className="mt-5 flex items-center justify-center gap-3">
          <button
            type="button"
            onClick={() => scrollTo(active - 1)}
            disabled={active === 0}
            aria-label="Previous card"
            className="flex size-9 items-center justify-center rounded-full border border-edge bg-ink/80 text-white transition hover:border-jade disabled:cursor-not-allowed disabled:opacity-35"
          >
            ‹
          </button>
          <div className="flex items-center gap-2" role="tablist" aria-label="Choose step">
            {steps.map(([title], n) => (
              <button
                key={title}
                type="button"
                role="tab"
                aria-selected={n === active}
                aria-label={`Step ${n + 1}: ${title}`}
                onClick={() => scrollTo(n)}
                className={`h-2 rounded-full transition-all ${n === active ? "w-7 bg-jade" : "w-2 bg-slate-600 hover:bg-slate-400"}`}
              />
            ))}
          </div>
          <button
            type="button"
            onClick={() => scrollTo(active + 1)}
            disabled={active === steps.length - 1}
            aria-label="Next card"
            className="flex size-9 items-center justify-center rounded-full border border-edge bg-ink/80 text-white transition hover:border-jade disabled:cursor-not-allowed disabled:opacity-35"
          >
            ›
          </button>
        </div>
      </div>

      <div className="mx-auto mt-8 flex max-w-2xl flex-wrap items-center justify-center gap-x-6 gap-y-2 text-center text-sm text-slate-400">
        <span>Open with Multi or Cmd+Shift+T.</span>
        <a href={href("/teams/")} className="font-medium text-jade underline decoration-jade/40 underline-offset-4 hover:text-emerald-300">Teams →</a>
        <a href={href("/shared-memory/")} className="font-medium text-jade underline decoration-jade/40 underline-offset-4 hover:text-emerald-300">Shared Memory →</a>
        <a href={`${REPO}/blob/main/docs/teams.md`} rel="noopener" className="underline underline-offset-4 hover:text-white">Teams guide</a>
      </div>
    </section>
  );
}
