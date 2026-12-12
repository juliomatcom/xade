import { useTranslation } from "react-i18next";
import { Footer, GitHubIcon, Header, REPO } from "./Layout";
import Backdrop from "./Backdrop";
import { docsUrl, limits, questions, rows, steps } from "./rewindContent";
import { href } from "./i18n";

export default function Rewind() {
  const { t } = useTranslation();
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-6xl px-3 sm:px-6">
        <section data-toc={t("toc.rewind.hero")} className="relative pb-16 pt-8 text-center md:pb-20 md:pt-12">
          <p className="mb-5 font-mono text-base font-medium uppercase tracking-[0.2em] text-jade sm:text-xl">{t("rewind.hero.eyebrow")}</p>
          <h1 className="mx-auto max-w-4xl text-balance text-4xl font-semibold leading-[1.08] tracking-tight text-white sm:text-6xl">
            {t("rewind.hero.heading")}{" "}
            <span className="bg-gradient-to-r from-emerald-300 to-jade-deep bg-clip-text text-transparent">{t("rewind.hero.headingAccent")}</span>
          </h1>
          <p className="mx-auto mt-6 max-w-3xl text-balance text-lg text-slate-300">{t("rewind.hero.intro")}</p>
          <p className="mt-6 inline-flex items-center gap-1.5 rounded-lg border border-jade-deep/50 bg-ink/90 px-3.5 py-1.5 font-mono text-xs text-emerald-200">
            <svg viewBox="0 0 16 16" className="size-3.5 text-jade" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M3.2 5.2A5.5 5.5 0 1 1 2.5 8" />
              <path d="M2.5 2.5v3h3" />
              <path d="M8 5.2V8l2 1.2" />
            </svg>
            {t("rewind.hero.button")}
          </p>
          <div className="mt-8 flex flex-wrap justify-center gap-3">
            <a href={href("/#install")} className="rounded-lg bg-jade-deep px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] ring-1 ring-emerald-400/40 transition hover:bg-emerald-600">{t("rewind.hero.cta")}</a>
            <a href={REPO} rel="noopener" className="flex items-center gap-2 rounded-lg border border-edge bg-ink/85 px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] transition hover:border-slate-500">
              <GitHubIcon /> {t("rewind.hero.github")}
            </a>
          </div>

          <figure className="mx-auto mt-12 max-w-4xl overflow-hidden rounded-2xl border border-edge bg-ink/90 p-3 shadow-[0_20px_60px_rgb(0_0_0/0.55)] sm:p-5">
            <svg viewBox="0 0 820 310" className="w-full h-auto" role="img" aria-label={t("rewind.hero.heading") + " " + t("rewind.hero.headingAccent")} xmlns="http://www.w3.org/2000/svg" fontFamily="Inter, system-ui, sans-serif">
              <defs>
                <marker id="rw-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto">
                  <path d="M0 1 L10 5 L0 9 z" fill="#34d399" />
                </marker>
              </defs>
              <rect width="820" height="310" rx="12" fill="#0d1117" />

              {/* Left column: Session Timeline */}
              <text x="28" y="34" fill="#94a3b8" fontSize="12" fontWeight="600" letterSpacing="0.08em">SESSION TIMELINE</text>

              {/* Turn 1 (Kept) */}
              <g transform="translate(28, 50)">
                <rect width="340" height="64" rx="8" fill="#161b22" stroke="#30363d" strokeWidth="1.2" />
                <text x="14" y="24" fill="#e2e8f0" fontSize="13" fontWeight="600">Turn 1</text>
                <text x="14" y="45" fill="#94a3b8" fontSize="12" fontFamily="ui-monospace, SFMono-Regular, monospace">calc.rs → 1 + 1</text>
                <rect x="274" y="18" width="52" height="24" rx="5" fill="#0f291e" stroke="#10b981" strokeOpacity="0.45" />
                <text x="300" y="34" fill="#6ee7b7" fontSize="11" fontWeight="600" textAnchor="middle">Kept</text>
              </g>

              {/* Turn 2 (Rewind clicked here) */}
              <g transform="translate(28, 128)">
                <rect width="340" height="72" rx="8" fill="#18221e" stroke="#10b981" strokeWidth="1.6" />
                <text x="14" y="24" fill="#ffffff" fontSize="13" fontWeight="600">Turn 2</text>
                <text x="14" y="45" fill="#cbd5e1" fontSize="12" fontFamily="ui-monospace, SFMono-Regular, monospace">calc.rs → 2 + 2   +tmp.rs</text>
                <text x="14" y="61" fill="#6ee7b7" fontSize="10.5">Click Rewind here to roll back Turn 2 &amp; 3</text>
                <rect x="252" y="12" width="76" height="26" rx="6" fill="#059669" />
                <text x="290" y="29" fill="#ffffff" fontSize="11.5" fontWeight="600" textAnchor="middle">↺ Rewind</text>
              </g>

              {/* Turn 3 (Fading out) */}
              <g transform="translate(28, 214)" opacity="0.42">
                <rect width="340" height="64" rx="8" fill="#161b22" stroke="#475569" strokeDasharray="4 4" strokeWidth="1.2" />
                <text x="14" y="24" fill="#cbd5e1" fontSize="13" fontWeight="600">Turn 3</text>
                <text x="14" y="45" fill="#94a3b8" fontSize="12" fontFamily="ui-monospace, SFMono-Regular, monospace">calc.rs → 3 + 3</text>
                <text x="326" y="36" fill="#f87171" fontSize="11" fontWeight="600" textAnchor="end">Erased</text>
              </g>

              {/* Connector arrow */}
              <path d="M376 164 L424 164" stroke="#34d399" strokeWidth="2.2" markerEnd="url(#rw-arrow)" />

              {/* Right column: Working Tree Result */}
              <text x="440" y="34" fill="#94a3b8" fontSize="12" fontWeight="600" letterSpacing="0.08em">YOUR WORKING TREE AFTER REWIND</text>
              <g transform="translate(440, 50)">
                <rect width="352" height="228" rx="10" fill="#12171e" stroke="#30363d" strokeWidth="1.2" />

                {/* File 1: Restored */}
                <g transform="translate(16, 18)">
                  <rect width="320" height="44" rx="6" fill="#0f291e" stroke="#10b981" strokeOpacity="0.4" />
                  <text x="14" y="27" fill="#e2e8f0" fontSize="12.5" fontFamily="ui-monospace, SFMono-Regular, monospace">calc.rs</text>
                  <text x="306" y="27" fill="#6ee7b7" fontSize="11.5" fontWeight="600" textAnchor="end">Restored → 1 + 1</text>
                </g>

                {/* File 2: Removed */}
                <g transform="translate(16, 72)">
                  <rect width="320" height="44" rx="6" fill="#2a1419" stroke="#f87171" strokeOpacity="0.4" />
                  <text x="14" y="27" fill="#e2e8f0" fontSize="12.5" fontFamily="ui-monospace, SFMono-Regular, monospace">tmp.rs</text>
                  <text x="306" y="27" fill="#fca5a5" fontSize="11.5" fontWeight="600" textAnchor="end">Removed</text>
                </g>

                {/* File 3: Untouched user work */}
                <g transform="translate(16, 126)">
                  <rect width="320" height="44" rx="6" fill="#161b22" stroke="#30363d" />
                  <text x="14" y="27" fill="#cbd5e1" fontSize="12.5" fontFamily="ui-monospace, SFMono-Regular, monospace">notes.md (your edits)</text>
                  <text x="306" y="27" fill="#94a3b8" fontSize="11.5" fontWeight="600" textAnchor="end">Untouched</text>
                </g>

                {/* Footer bar */}
                <text x="18" y="202" fill="#94a3b8" fontSize="11.5">Git commits &amp; branches untouched · Agent starts fresh from Turn 1</text>
              </g>
            </svg>
          </figure>
        </section>

        <section data-toc={t("toc.rewind.how")} className="pb-20" aria-labelledby="how">
          <h2 id="how" className="text-3xl font-semibold tracking-tight text-white">{t("rewind.how.title")}</h2>
          <dl className="mt-10 grid gap-x-10 divide-y divide-edge border-y border-edge md:grid-cols-2">
            {steps.map((id) => (
              <div key={id} className="py-5">
                <dt className="text-base font-semibold text-white">{t(`rewind.how.steps.${id}.title`)}</dt>
                <dd className="mt-1.5 text-sm leading-relaxed text-slate-400">{t(`rewind.how.steps.${id}.text`)}</dd>
              </div>
            ))}
          </dl>
        </section>

        <section data-toc={t("toc.rewind.files")} className="pb-20" aria-labelledby="files">
          <h2 id="files" className="text-3xl font-semibold tracking-tight text-white">{t("rewind.table.title")}</h2>
          <div className="mt-8 overflow-x-auto rounded-2xl border border-edge bg-ink/85">
            <table className="w-full min-w-[36rem] text-left text-sm leading-relaxed">
              <thead className="bg-slab text-white">
                <tr>
                  <th scope="col" className="p-4 font-semibold">{t("rewind.table.situation")}</th>
                  <th scope="col" className="p-4 font-semibold">{t("rewind.table.result")}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-edge">
                {rows.map((id) => (
                  <tr key={id} className="align-top">
                    <th scope="row" className="p-4 font-medium text-white">{t(`rewind.table.rows.${id}.situation`)}</th>
                    <td className="p-4 text-slate-400">{t(`rewind.table.rows.${id}.result`)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>

        <section data-toc={t("toc.rewind.limits")} className="pb-20" aria-labelledby="limits">
          <h2 id="limits" className="text-3xl font-semibold tracking-tight text-white">{t("rewind.limits.title")}</h2>
          <p className="mt-3 max-w-2xl text-slate-400">{t("rewind.limits.intro")}</p>
          <dl className="mt-8 grid gap-x-10 divide-y divide-edge border-y border-edge md:grid-cols-2">
            {limits.map((id) => (
              <div key={id} className="py-5">
                <dt className="text-base font-semibold text-white">{t(`rewind.limits.items.${id}.title`)}</dt>
                <dd className="mt-1.5 text-sm leading-relaxed text-slate-400">{t(`rewind.limits.items.${id}.text`)}</dd>
              </div>
            ))}
          </dl>
          <div className="mt-8 flex flex-wrap items-center gap-6 text-sm">
            <a href={docsUrl} rel="noopener" className="font-medium text-jade underline decoration-jade/40 underline-offset-4 hover:text-emerald-300">{t("rewind.docsLink")} →</a>
            <a href={href("/teams/")} className="text-slate-300 underline underline-offset-4 hover:text-white">{t("rewind.teamsLink")}</a>
          </div>
        </section>

        <section data-toc={t("toc.rewind.questions")} className="pb-20" aria-labelledby="questions">
          <h2 id="questions" className="text-3xl font-semibold tracking-tight text-white">{t("rewind.faq.title")}</h2>
          <div className="mt-8 divide-y divide-edge rounded-2xl border border-edge bg-ink/85">
            {questions.map((id) => (
              <article key={id} className="p-6">
                <h3 className="text-lg font-medium text-white">{t(`rewind.faq.items.${id}.q`)}</h3>
                <p className="mt-2 leading-relaxed text-slate-400">{t(`rewind.faq.items.${id}.a`)}</p>
              </article>
            ))}
          </div>
          <script
            type="application/ld+json"
            dangerouslySetInnerHTML={{
              __html: JSON.stringify({
                "@context": "https://schema.org",
                "@type": "FAQPage",
                mainEntity: questions.map((id) => ({ "@type": "Question", name: t(`rewind.faq.items.${id}.q`), acceptedAnswer: { "@type": "Answer", text: t(`rewind.faq.items.${id}.a`) } })),
              }),
            }}
          />
        </section>
      </main>
      <Footer />
    </div>
  );
}
