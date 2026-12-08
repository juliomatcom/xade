import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CursorIcon } from "./Carousel";
import { clis } from "./Clis";
import { Footer, GitHubIcon, Header, REPO } from "./Layout";
import Backdrop from "./Backdrop";
import { activeLocale, href } from "./i18n";

const WIDTH = 2960;
const HEIGHT = 1620;

type MarkId = 12 | 19 | 20;
type DemoMode = "background" | "foreground";

const MARKS: {
  id: MarkId;
  role: string;
  label: string;
  call: string;
  ack: string;
  cursor: { x: string; y: string };
}[] = [
  {
    id: 12,
    role: "channel",
    label: "#releases",
    call: 'computer(action="click", mark=12)',
    ack: "ok; focus=Team chat — #releases; marks stale",
    cursor: { x: "18%", y: "44%" },
  },
  {
    id: 19,
    role: "textbox",
    label: "Message #releases",
    call: 'computer(action="type", mark=19, text="v0.22.0 is live")',
    ack: "ok; typed 15 chars; focus=Team chat — #releases",
    cursor: { x: "58%", y: "84%" },
  },
  {
    id: 20,
    role: "button",
    label: "Send",
    call: 'computer(action="click", mark=20)',
    ack: "ok; focus=Team chat — #releases; marks stale",
    cursor: { x: "88%", y: "84%" },
  },
];

const controls = ["stop", "one", "xade", "sandbox"] as const;
const questions = ["which", "platforms", "see", "stored", "leaves"] as const;

function HeroVideo() {
  const { t } = useTranslation();
  const locale = activeLocale();
  const vttLang = locale.toLowerCase();
  const ref = useRef<HTMLVideoElement>(null);
  const [playing, setPlaying] = useState(false);

  useEffect(() => {
    const v = ref.current;
    if (!v) return;
    if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
      v.muted = true;
      v.play().catch(() => {});
    }
  }, []);

  const toggle = () => {
    const v = ref.current;
    if (!v) return;
    if (v.paused) v.play().catch(() => {});
    else v.pause();
  };

  return (
    <div className="relative mt-12">
      {/* Ambient emerald + amber desktop glow */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute -inset-x-6 -top-8 bottom-0 -z-10 rounded-full bg-[radial-gradient(ellipse_at_50%_20%,rgb(16_185_129/0.18),transparent_65%),radial-gradient(ellipse_at_80%_90%,rgb(245_158_11/0.1),transparent_60%)] blur-2xl"
      />

      <div
        className="group relative w-full overflow-hidden rounded-xl border border-edge bg-ink shadow-[0_30px_120px_-20px_rgb(16_185_129/0.28)]"
        style={{ aspectRatio: `${WIDTH} / ${HEIGHT}` }}
      >
        <video
          ref={ref}
          poster="/computer-use-poster.webp"
          width={WIDTH}
          height={HEIGHT}
          muted
          loop
          playsInline
          preload="metadata"
          aria-label={t("computerUse.stage.videoAlt")}
          onPlay={() => setPlaying(true)}
          onPause={() => setPlaying(false)}
          className="size-full object-cover"
        >
          <source src="/computer-use.webm" type="video/webm" />
          <source src="/computer-use.mp4" type="video/mp4" />
          <track kind="captions" src={`/captions/computer-use.${vttLang}.vtt`} srcLang={locale} label={t("computerUse.hero.eyebrow")} default />
          <img src="/computer-use-poster.webp" alt={t("computerUse.stage.videoAlt")} width={WIDTH} height={HEIGHT} />
        </video>

        <button
          onClick={toggle}
          aria-label={playing ? t("home.carousel.pause") : t("home.carousel.play")}
          className="absolute bottom-4 right-4 inline-flex items-center gap-2 rounded-full border border-slate-500/60 bg-ink/85 px-3.5 py-1.5 text-xs font-medium text-slate-100 backdrop-blur transition hover:border-jade hover:text-white"
        >
          {playing ? (
            <svg className="size-3.5" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
              <rect x="6" y="5" width="4" height="14" rx="1" />
              <rect x="14" y="5" width="4" height="14" rx="1" />
            </svg>
          ) : (
            <svg className="size-3.5 translate-x-0.5" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
              <polygon points="6 4 20 12 6 20 6 4" />
            </svg>
          )}
          <span>{playing ? t("home.carousel.pause") : t("home.carousel.play")}</span>
        </button>
      </div>

      {/* Supported CLI icons + platform rail */}
      <div className="mt-6 flex flex-col items-center gap-3">
        <ul aria-label={t("home.clis.label")} className="flex flex-wrap items-center justify-center gap-5">
          {([clis.claude, clis.codex, clis.opencode, clis.copilot, clis.local] as { name: string; icon: string; href?: string }[]).map((cli) => {
            const label = cli.name === "Codex" ? "Codex ≥ 0.171" : cli.name;
            const img = <img src={cli.icon} alt={label} width={28} height={28} className="size-7" />;
            return (
              <li key={cli.name} title={label}>
                {cli.href ? (
                  <a href={href(cli.href)} title={label} className="inline-block transition hover:opacity-80">
                    {img}
                  </a>
                ) : (
                  img
                )}
              </li>
            );
          })}
        </ul>
        <p className="font-mono text-xs text-slate-400">{t("computerUse.stage.platforms")}</p>
      </div>
    </div>
  );
}

function InteractiveInspector() {
  const { t } = useTranslation();
  const [mode, setMode] = useState<DemoMode>("background");
  const [active, setActive] = useState<MarkId>(19);
  const current = MARKS.find((m) => m.id === active) ?? MARKS[1];

  return (
    <section data-toc={t("toc.computerUse.inspector")} className="py-20" aria-labelledby="inspector">
      <div className="flex flex-col gap-6 md:flex-row md:items-end md:justify-between">
        <div className="max-w-2xl">
          <p className="font-mono text-sm uppercase tracking-[0.2em] text-jade">{t("computerUse.inspector.eyebrow")}</p>
          <h2 id="inspector" className="mt-2 text-3xl font-semibold tracking-tight text-white sm:text-4xl">
            {t("computerUse.inspector.title")}
          </h2>
          <p className="mt-3 text-base leading-relaxed text-slate-400">{t("computerUse.inspector.subtitle")}</p>
        </div>

        {/* Mode toggle — replaces boring "Two ways to drive" cards */}
        <div className="inline-flex shrink-0 self-start border border-edge bg-ink p-1 font-mono text-xs md:self-auto" role="tablist" aria-label={t("computerUse.inspector.modeLabel")}>
          <button
            role="tab"
            aria-selected={mode === "background"}
            onClick={() => setMode("background")}
            className={`px-3.5 py-2 transition ${mode === "background" ? "bg-jade text-ink font-semibold" : "text-slate-300 hover:text-white"}`}
          >
            {t("computerUse.modes.background.title")}
          </button>
          <button
            role="tab"
            aria-selected={mode === "foreground"}
            onClick={() => setMode("foreground")}
            className={`px-3.5 py-2 transition ${mode === "foreground" ? "bg-amber-400 text-ink font-semibold" : "text-slate-300 hover:text-white"}`}
          >
            {t("computerUse.modes.foreground.title")}
          </button>
        </div>
      </div>

      {/* Mode explanation banner — hairline, not a card */}
      <p className="mt-5 border-l-2 border-jade/70 pl-4 text-sm leading-relaxed text-slate-300">
        {mode === "background" ? t("computerUse.modes.background.text") : t("computerUse.modes.foreground.text")}
      </p>

      {/* Live 2-pane blueprint: AX tree left, synthetic desktop target right */}
      <div className="mt-8 grid border-y border-edge lg:grid-cols-12">
        {/* Left: Accessibility Tree & Tool Call */}
        <div className="border-b border-edge py-6 pr-0 lg:col-span-5 lg:border-b-0 lg:border-r lg:pr-8">
          <div className="flex items-center justify-between font-mono text-[11px] uppercase tracking-wider text-slate-500">
            <span>observe() → accessibility tree</span>
            <span className="text-jade">{t("computerUse.inspector.pickHint")}</span>
          </div>

          <div className="mt-4 space-y-1.5 font-mono text-xs">
            {MARKS.map((m) => {
              const selected = m.id === active;
              return (
                <button
                  key={m.id}
                  onMouseEnter={() => setActive(m.id)}
                  onClick={() => setActive(m.id)}
                  className={`flex w-full items-center gap-2.5 border px-3 py-2.5 text-left transition ${
                    selected
                      ? "border-jade/70 bg-jade/10 text-white"
                      : "border-transparent text-slate-400 hover:border-edge hover:text-slate-200"
                  }`}
                >
                  <span className={`px-1.5 py-0.5 text-[11px] font-semibold ${selected ? "bg-jade text-ink" : "bg-slab text-jade"}`}>
                    [{m.id}]
                  </span>
                  <span className="text-slate-500">{m.role}</span>
                  <span className="truncate font-medium">"{m.label}"</span>
                </button>
              );
            })}
          </div>

          <div className="mt-6 border-t border-edge pt-4 font-mono text-xs">
            <div className="text-slate-500">$ {current.call}</div>
            <div className="mt-1.5 text-emerald-300">→ {current.ack}</div>
          </div>
        </div>

        {/* Right: Target Desktop Window Blueprint */}
        <div className="relative flex flex-col justify-between py-6 lg:col-span-7 lg:pl-8">
          <div className="flex items-center justify-between font-mono text-[11px] text-slate-500">
            <span>Team chat — #releases</span>
            <span className={mode === "background" ? "text-jade" : "text-amber-300"}>
              {mode === "background" ? t("computerUse.inspector.bgStatus") : t("computerUse.inspector.fgStatus")}
            </span>
          </div>

          {/* Schematic target app window */}
          <div className="relative mt-4 h-64 overflow-hidden border border-edge bg-slab/50 font-mono text-xs">
            {/* Window chrome */}
            <div className="flex items-center gap-1.5 border-b border-edge bg-ink/80 px-3 py-2 text-[11px] text-slate-500">
              <span className="size-2 rounded-full bg-slate-700" />
              <span className="size-2 rounded-full bg-slate-700" />
              <span className="size-2 rounded-full bg-slate-700" />
              <span className="ml-2 text-slate-300">Team chat</span>
            </div>

            <div className="grid h-[calc(100%-33px)] grid-cols-12">
              {/* Sidebar */}
              <div className="col-span-4 border-r border-edge p-3 text-[11px]">
                <div className="text-slate-500"># general</div>
                <button
                  type="button"
                  onClick={() => setActive(12)}
                  className={`mt-2 flex w-full items-center justify-between px-2 py-1 text-left transition ${
                    active === 12
                      ? "bg-jade/20 text-white ring-1 ring-jade"
                      : "text-slate-300 hover:bg-ink/60"
                  }`}
                >
                  <span># releases</span>
                  <span className="text-[10px] text-jade">[12]</span>
                </button>
                <div className="mt-2 text-slate-600"># engineering</div>
              </div>

              {/* Messages + composer */}
              <div className="col-span-8 flex flex-col justify-between p-3">
                <div className="space-y-2 text-[11px]">
                  <div className="text-slate-500">
                    <span className="text-slate-300">ci-bot</span> · 14:18 — macOS arm64 &amp; Linux builds green
                  </div>
                  <div className={`transition-opacity duration-300 ${active === 20 ? "opacity-100" : "opacity-50"}`}>
                    <span className="text-jade">you</span> · now — v0.22.0 is live
                  </div>
                </div>

                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setActive(19)}
                    className={`flex flex-1 items-center justify-between border px-2.5 py-1.5 text-left text-[11px] transition ${
                      active === 19
                        ? "border-jade bg-jade/15 text-white"
                        : "border-edge bg-ink/60 text-slate-400"
                    }`}
                  >
                    <span>{active === 19 || active === 20 ? "v0.22.0 is live" : "Message #releases"}</span>
                    <span className="text-[10px] text-jade">[19]</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => setActive(20)}
                    className={`border px-2.5 py-1.5 text-[11px] font-semibold transition ${
                      active === 20
                        ? "border-jade bg-jade text-ink"
                        : "border-edge bg-ink/80 text-slate-300"
                    }`}
                  >
                    Send <span className="opacity-70">[20]</span>
                  </button>
                </div>
              </div>
            </div>

            {/* Animated Cursor Indicator */}
            <div
              className="pointer-events-none absolute transition-all duration-500 ease-out"
              style={
                mode === "foreground"
                  ? { left: current.cursor.x, top: current.cursor.y }
                  : { left: "6%", top: "14%" }
              }
            >
              <div className={`flex items-center gap-1.5 ${mode === "foreground" ? "text-amber-300" : "text-slate-400"}`}>
                <CursorIcon className="size-5 drop-shadow-[0_2px_6px_rgb(0_0_0/0.9)]" />
                <span className="bg-ink/90 px-1.5 py-0.5 text-[10px] uppercase tracking-wider">
                  {mode === "foreground" ? "OS cursor" : "your cursor stays free"}
                </span>
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}

export default function ComputerUse() {
  const { t } = useTranslation();
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-6xl px-3 sm:px-6">
        {/* Hero */}
        <section data-toc={t("toc.computerUse.hero")} className="relative pb-10 pt-8 text-center md:pt-12">
          <div className="inline-flex items-center gap-2.5 border border-jade/40 bg-jade/10 px-3.5 py-1.5 font-mono text-sm font-medium uppercase tracking-[0.2em] text-jade">
            <CursorIcon className="size-4" />
            <span>{t("computerUse.hero.eyebrow")}</span>
          </div>

          <h1 className="mx-auto mt-6 max-w-4xl text-balance text-4xl font-semibold leading-[1.06] tracking-tight text-white sm:text-6xl">
            {t("computerUse.hero.heading")}{" "}
            <span className="bg-gradient-to-r from-emerald-300 to-jade-deep bg-clip-text text-transparent">
              {t("computerUse.hero.headingAccent")}
            </span>
          </h1>
          <p className="mx-auto mt-6 max-w-2xl text-balance text-lg text-slate-300">{t("computerUse.hero.intro")}</p>

          <div className="mt-8 flex flex-wrap justify-center gap-3">
            <a
              href={href("/#install")}
              className="inline-flex items-center gap-2 rounded-lg bg-jade-deep px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] ring-1 ring-emerald-400/40 transition hover:bg-emerald-600"
            >
              <CursorIcon className="size-4" />
              {t("computerUse.hero.cta")}
            </a>
            <a
              href={REPO}
              rel="noopener"
              className="flex items-center gap-2 rounded-lg border border-edge bg-ink/85 px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] transition hover:border-slate-500"
            >
              <GitHubIcon /> {t("computerUse.hero.github")}
            </a>
          </div>

          <HeroVideo />
        </section>

        {/* Interactive Accessibility Tree + Background/OS Cursor Live Stage */}
        <InteractiveInspector />

        {/* Honest Editorial Split: Where it shines vs. When NOT to use it (zero cards) */}
        <section data-toc={t("toc.computerUse.when")} className="border-t border-edge py-20" aria-labelledby="when">
          <div className="grid gap-12 md:grid-cols-12 md:gap-0">
            <div className="md:col-span-7 md:border-r md:border-edge md:pr-12">
              <p className="font-mono text-sm uppercase tracking-[0.2em] text-jade">{t("computerUse.when.goodEyebrow")}</p>
              <h2 id="when" className="mt-2 text-3xl font-semibold tracking-tight text-white">
                {t("computerUse.when.goodTitle")}
              </h2>
              <ul className="mt-6 space-y-4 text-base leading-relaxed text-slate-300">
                {(["native", "loggedIn", "glue", "background"] as const).map((k) => (
                  <li key={k} className="flex items-start gap-3">
                    <span className="mt-2 size-1.5 shrink-0 bg-jade" />
                    <span>{t(`computerUse.when.goodItems.${k}`)}</span>
                  </li>
                ))}
              </ul>
            </div>

            <div className="flex flex-col justify-center md:col-span-5 md:pl-12">
              <p className="font-mono text-sm uppercase tracking-[0.2em] text-amber-400">{t("computerUse.when.ruleEyebrow")}</p>
              <blockquote className="mt-3 text-2xl font-medium leading-snug tracking-tight text-white">
                “{t("computerUse.when.ruleQuote")}”
              </blockquote>
              <p className="mt-4 text-sm leading-relaxed text-slate-400">{t("computerUse.when.ruleDetail")}</p>
            </div>
          </div>
        </section>

        {/* Safety Rail anchored by physical keycaps (zero cards) */}
        <section data-toc={t("toc.computerUse.control")} className="border-t border-edge py-20" aria-labelledby="control">
          <div className="grid gap-12 lg:grid-cols-12">
            <div className="lg:col-span-4">
              <p className="font-mono text-sm uppercase tracking-[0.2em] text-amber-400">{t("computerUse.control.eyebrow")}</p>
              <h2 id="control" className="mt-2 text-3xl font-semibold tracking-tight text-white">
                {t("computerUse.control.title")}
              </h2>
              {/* Tactile physical keycap cluster */}
              <div className="mt-6 inline-flex flex-wrap items-center gap-1.5 font-mono text-xs text-amber-200" aria-label="Control Alt Shift K">
                {["Ctrl", "Alt", "Shift", "K"].map((k) => (
                  <kbd
                    key={k}
                    className="inline-flex h-9 min-w-9 items-center justify-center border border-amber-400/50 bg-amber-950/50 px-2.5 font-semibold shadow-[0_3px_0_rgb(245_158_11/0.35)]"
                  >
                    {k}
                  </kbd>
                ))}
              </div>
            </div>

            <dl className="divide-y divide-edge border-y border-edge lg:col-span-8">
              {controls.map((id, idx) => (
                <div key={id} className="grid gap-2 py-5 sm:grid-cols-12 sm:gap-6">
                  <dt className="flex items-baseline gap-3 text-base font-semibold text-white sm:col-span-5">
                    <span className="font-mono text-base font-semibold tabular-nums text-jade/80">{`0${idx + 1}`}</span>
                    <span>{t(`computerUse.control.items.${id}.title`)}</span>
                  </dt>
                  <dd className="text-sm leading-relaxed text-slate-400 sm:col-span-7">
                    {t(`computerUse.control.items.${id}.text`)}
                  </dd>
                </div>
              ))}
            </dl>
          </div>
        </section>

        {/* Typographic Accordion FAQ (no card box) */}
        <section data-toc={t("toc.computerUse.questions")} className="border-t border-edge py-20" aria-labelledby="questions">
          <div className="grid gap-10 lg:grid-cols-12">
            <div className="lg:col-span-4">
              <h2 id="questions" className="text-3xl font-semibold tracking-tight text-white">
                {t("computerUse.faq.title")}
              </h2>
            </div>
            <div className="divide-y divide-edge border-y border-edge lg:col-span-8">
              {questions.map((id) => (
                <details key={id} className="group py-5" open={id === "which"}>
                  <summary className="flex cursor-pointer list-none items-center justify-between gap-4 text-lg font-medium text-white">
                    <span>{t(`computerUse.faq.items.${id}.q`)}</span>
                    <span className="font-mono text-slate-500 transition group-open:rotate-45 group-open:text-jade">+</span>
                  </summary>
                  <p className="mt-3 max-w-2xl text-sm leading-relaxed text-slate-400">
                    {t(`computerUse.faq.items.${id}.a`)}
                  </p>
                </details>
              ))}
            </div>
          </div>
          <script
            type="application/ld+json"
            dangerouslySetInnerHTML={{
              __html: JSON.stringify({
                "@context": "https://schema.org",
                "@type": "FAQPage",
                mainEntity: questions.map((id) => ({
                  "@type": "Question",
                  name: t(`computerUse.faq.items.${id}.q`),
                  acceptedAnswer: { "@type": "Answer", text: t(`computerUse.faq.items.${id}.a`) },
                })),
              }),
            }}
          />
        </section>

        {/* Minimal typographic CTA (no card box) */}
        <section data-toc={t("toc.computerUse.cta")} className="border-t border-edge py-20 text-center" aria-labelledby="cta">
          <div className="mx-auto inline-flex size-12 items-center justify-center border border-jade/40 bg-jade/10 text-jade">
            <CursorIcon className="size-6" />
          </div>
          <h2 id="cta" className="mt-5 text-3xl font-semibold tracking-tight text-white sm:text-4xl">
            {t("computerUse.cta.title")}
          </h2>
          <p className="mx-auto mt-3 max-w-xl text-sm leading-relaxed text-slate-400">{t("computerUse.cta.body")}</p>
          <div className="mt-7 flex flex-wrap justify-center gap-3">
            <a
              href={href("/#install")}
              className="rounded-lg bg-jade-deep px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] ring-1 ring-emerald-400/40 transition hover:bg-emerald-600"
            >
              {t("computerUse.hero.cta")}
            </a>
            <a
              href={REPO}
              rel="noopener"
              className="flex items-center gap-2 rounded-lg border border-edge bg-ink/85 px-6 py-3 text-sm font-semibold text-white transition hover:border-slate-500"
            >
              <GitHubIcon /> {t("computerUse.hero.github")}
            </a>
          </div>
        </section>
      </main>
      <Footer />
    </div>
  );
}
