import { useState } from "react";
import { useTranslation } from "react-i18next";
import { getCharts, type Metric } from "./benchmarks";

function Bars({ metrics }: { metrics: Metric[] }) {
  const max = (unit: string) => Math.max(...metrics.filter((m) => m.unit === unit).flatMap((m) => [m.xade, m.t3]));
  return (
    <dl className="mt-5 space-y-4">
      {metrics.map(({ label, unit, digits, xade, t3, detail }) => (
        <div key={label}>
          <dt className="text-sm text-slate-300">{label}</dt>
          {(
            [
              ["Xade Code", xade, "bg-jade"],
              ["T3 Code", t3, "bg-slate-500"],
            ] as const
          ).map(([name, value, color]) => (
            <dd key={name} className="mt-1.5 grid grid-cols-[3.75rem_1fr_4.5rem] items-center gap-2 font-mono text-xs text-slate-300">
              <span>{name}</span>
              <span aria-hidden="true">
                <span className={`block h-2.5 rounded-r ${color}`} style={{ width: `${(value / max(unit)) * 100}%` }} />
              </span>
              <span className="text-right tabular-nums">
                {value.toFixed(digits)}
                {unit === "%" ? unit : ` ${unit}`}
              </span>
            </dd>
          ))}
          {detail && <dd className="mt-1.5 text-xs text-slate-400">{detail}</dd>}
        </div>
      ))}
    </dl>
  );
}

/** Xade Code against T3 Code, one chart per slide. Every slide stays in the DOM for crawlers. */
export default function SpeedCharts() {
  const { t } = useTranslation();
  const charts = getCharts(t);
  const [i, setI] = useState(0);
  return (
    <div role="region" aria-roledescription="carousel" aria-label={t("home.charts.region")} className="min-w-0 rounded-xl border border-edge bg-ink/60 p-5 sm:p-6">
      {/* Slides share one grid cell, so the box keeps the height of the tallest. */}
      <div className="grid">
        {charts.map((c, n) => (
          <figure key={c.tab} className={`min-w-0 [grid-area:1/1] ${n === i ? "" : "invisible"}`}>
            <h3 className="font-semibold text-white">
              {c.title}
              <span className="text-jade">*</span>
            </h3>
            <p className="mt-1 text-xs text-slate-400">{t("home.charts.lowerIsBetter")}</p>
            <Bars metrics={c.metrics} />
            <figcaption className="mt-5 text-xs leading-relaxed text-slate-400">
              <span className="text-jade">*</span> {c.footnote}{" "}
              {c.sources.map(([label, url]) => (
                <a key={url} href={url} rel="noopener" className="mr-3 underline hover:text-white">{label}</a>
              ))}
            </figcaption>
          </figure>
        ))}
      </div>
      {charts.length > 1 && (
        <div className="mt-5 flex flex-wrap justify-center gap-2" role="tablist" aria-label={t("home.charts.choose")}>
          {charts.map((c, n) => (
            <button
              key={c.tab}
              type="button"
              role="tab"
              aria-selected={n === i}
              onClick={() => setI(n)}
              className={`rounded-full border px-4 py-1.5 text-sm transition ${n === i ? "border-jade bg-jade/15 text-white" : "border-edge text-slate-400 hover:text-white"}`}
            >
              {c.tab}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
