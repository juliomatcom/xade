import type { TFunction } from "i18next";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { activeLocale } from "./i18n";

// A video slide shows `src` until it plays: keep that still small, it is the largest paint of the page.
type SlideIcon = "multi" | "computer" | "terminals" | "home" | "usage";
type Slide = { label: string; src: string; alt: string; icon: SlideIcon; video?: string };

const getSlides = (t: TFunction): Slide[] => [
  { label: t("home.carousel.multi.label"), src: "/app-poster.webp", icon: "multi", video: "/multi-session", alt: t("home.carousel.multi.alt") },
  { label: t("home.carousel.computer.label"), src: "/computer-use-poster.webp", icon: "computer", video: "/computer-use", alt: t("home.carousel.computer.alt") },
  { label: t("home.carousel.terminals.label"), src: "/app-terminals.webp", icon: "terminals", alt: t("home.carousel.terminals.alt") },
  { label: t("home.carousel.home.label"), src: "/app-home.webp", icon: "home", alt: t("home.carousel.home.alt") },
  { label: t("home.carousel.usage.label"), src: "/app-usage.webp", icon: "usage", alt: t("home.carousel.usage.alt") },
];

export function CursorIcon({ className = "size-4 shrink-0" }: { className?: string }) {
  return (
    <svg className={className} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M5 3l14 9.5-6.2 1.4-2.8 6.1L5 3z" />
      <path d="M12.5 14l4 4" />
    </svg>
  );
}

export function ChartIcon() {
  return (
    <svg className="size-4 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="3" y="12" width="5" height="9" />
      <rect x="9.5" y="3" width="5" height="18" />
      <rect x="16" y="8" width="5" height="13" />
    </svg>
  );
}

function TabIcon({ kind }: { kind: SlideIcon }) {
  const props = { className: "size-4 shrink-0", viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", strokeWidth: 2, strokeLinecap: "round" as const, strokeLinejoin: "round" as const, "aria-hidden": true as const };
  if (kind === "multi") {
    return (
      <svg {...props}>
        <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" />
        <circle cx="9" cy="7" r="3" />
        <path d="M22 21v-2a4 4 0 0 0-3-3.87" />
        <path d="M16 4.13a3 3 0 0 1 0 5.74" />
      </svg>
    );
  }
  if (kind === "computer") {
    return <CursorIcon className="size-4 shrink-0" />;
  }
  if (kind === "terminals") {
    return (
      <svg {...props}>
        <polyline points="4 17 10 11 4 5" />
        <line x1="12" y1="19" x2="20" y2="19" />
      </svg>
    );
  }
  if (kind === "usage") {
    return <ChartIcon />;
  }
  return (
    <svg {...props}>
      <rect x="3" y="3" width="7" height="7" rx="1" />
      <rect x="14" y="3" width="7" height="7" rx="1" />
      <rect x="3" y="14" width="7" height="7" rx="1" />
      <rect x="14" y="14" width="7" height="7" rx="1" />
    </svg>
  );
}

const WIDTH = 2960;
const HEIGHT = 1620;
const STILL_MS = 6000;

const reducedMotion = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

// The demo video plays through, then the screenshots advance. Every slide stays in the DOM for crawlers.
export default function Carousel() {
  const { t } = useTranslation();
  const locale = activeLocale();
  const vttLang = locale.toLowerCase();
  const slides = getSlides(t);
  const [i, setI] = useState(0);
  const [hovered, setHovered] = useState(false);
  const [playing, setPlaying] = useState(false);
  const videos = useRef<Record<number, HTMLVideoElement | null>>({});
  const stopped = useRef(false); // the visitor pressed pause

  const go = (n: number) => setI((n + slides.length) % slides.length);

  // Only the active video slide plays; it never starts by itself under reduced motion.
  useEffect(() => {
    for (const [idx, el] of Object.entries(videos.current)) {
      if (!el) continue;
      if (Number(idx) !== i) {
        el.pause();
        el.currentTime = 0;
      } else if (!stopped.current && !reducedMotion()) {
        el.muted = true;
        el.play().catch(() => {});
      }
    }
    if (!slides[i].video) setPlaying(false);
  }, [i]);

  useEffect(() => {
    if (slides[i].video || hovered || reducedMotion()) return;
    const id = setTimeout(() => go(i + 1), STILL_MS);
    return () => clearTimeout(id);
  }, [i, hovered]);

  const toggle = () => {
    const v = videos.current[i];
    if (!v) return;
    stopped.current = !v.paused;
    if (v.paused) v.play().catch(() => {});
    else v.pause();
  };

  const ended = (idx: number) => {
    if (idx !== i) return;
    if (hovered) videos.current[idx]?.play().catch(() => {});
    else go(i + 1);
  };

  const layer = (n: number) =>
    `absolute inset-0 size-full transition-opacity ${n === i ? "opacity-100 delay-300 duration-500" : "pointer-events-none opacity-0 duration-300"}`;

  return (
    <div
      role="region"
      aria-roledescription="carousel"
      aria-label={t("home.carousel.region")}
      className="group relative"
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onFocus={() => setHovered(true)}
      onBlur={() => setHovered(false)}
    >
      <div className="relative w-full overflow-hidden rounded-xl border border-edge shadow-[0_30px_120px_-20px_rgb(16_185_129/0.3)]" style={{ aspectRatio: `${WIDTH} / ${HEIGHT}` }}>
        {slides.map((s, n) =>
          s.video ? (
            <video
              key={s.label}
              ref={(el) => {
                videos.current[n] = el;
              }}
              poster={s.src}
              width={WIDTH}
              height={HEIGHT}
              muted
              playsInline
              preload="metadata"
              aria-label={s.alt}
              aria-hidden={n !== i}
              onPlay={() => n === i && setPlaying(true)}
              onPause={() => n === i && setPlaying(false)}
              onEnded={() => ended(n)}
              className={layer(n)}
            >
              <source src={`${s.video}.webm`} type="video/webm" />
              <source src={`${s.video}.mp4`} type="video/mp4" />
              <track kind="captions" src={`/captions${s.video}.${vttLang}.vtt`} srcLang={locale} label={s.label} default />
              <img src={s.src} alt={s.alt} width={WIDTH} height={HEIGHT} />
            </video>
          ) : (
            <img key={s.label} src={s.src} alt={s.alt} width={WIDTH} height={HEIGHT} loading="lazy" aria-hidden={n !== i} className={layer(n)} />
          ),
        )}
      </div>

      <button
        onClick={() => go(i - 1)}
        aria-label={t("home.carousel.previous")}
        className="absolute left-3 top-1/2 flex size-10 -translate-y-1/2 items-center justify-center rounded-full border border-edge bg-ink/70 text-white opacity-0 backdrop-blur transition hover:border-jade focus-visible:opacity-100 group-hover:opacity-100"
      >
        ‹
      </button>
      <button
        onClick={() => go(i + 1)}
        aria-label={t("home.carousel.next")}
        className="absolute right-3 top-1/2 flex size-10 -translate-y-1/2 items-center justify-center rounded-full border border-edge bg-ink/70 text-white opacity-0 backdrop-blur transition hover:border-jade focus-visible:opacity-100 group-hover:opacity-100"
      >
        ›
      </button>

      <div className="mt-5 flex flex-wrap items-center justify-center gap-2.5">
        <div className="flex flex-wrap items-center justify-center gap-2" role="tablist" aria-label={t("home.carousel.choose")}>
          {slides.map((s, n) => (
            <button
              key={s.label}
              role="tab"
              aria-selected={n === i}
              onClick={() => setI(n)}
              className={`inline-flex items-center gap-2 rounded-full border px-4 py-1.5 text-sm font-medium transition ${
                n === i
                  ? "border-jade bg-jade text-ink shadow-sm shadow-jade/25"
                  : "border-slate-600/80 bg-slab text-slate-200 hover:border-jade hover:text-white"
              }`}
            >
              <TabIcon kind={s.icon} />
              <span>{s.label}</span>
            </button>
          ))}
        </div>
        {slides[i].video && (
          <button
            onClick={toggle}
            aria-label={playing ? t("home.carousel.pause") : t("home.carousel.play")}
            title={playing ? t("home.carousel.pause") : t("home.carousel.play")}
            className="inline-flex size-9 items-center justify-center rounded-full border border-slate-600/80 bg-slab text-slate-200 transition hover:border-jade hover:text-white"
          >
            {playing ? (
              <svg className="size-4" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                <rect x="6" y="5" width="4" height="14" rx="1" />
                <rect x="14" y="5" width="4" height="14" rx="1" />
              </svg>
            ) : (
              <svg className="size-4 translate-x-0.5" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                <polygon points="6 4 20 12 6 20 6 4" />
              </svg>
            )}
          </button>
        )}
      </div>
    </div>
  );
}
