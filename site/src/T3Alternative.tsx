import { Footer, GitHubIcon, Header, INSTALL, INSTALL_WIN, REPO } from "./Layout";
import Backdrop from "./Backdrop";
import SpeedCharts from "./SpeedCharts";
import { measured } from "./benchmarks";
import { Card, Crossed, DownloadBars, reasonStyles } from "./T3Art";
import { useTranslation } from "react-i18next";
import { checked, downloads, questions, reasons, rows, sources, stats } from "./t3Content";
import { href } from "./i18n";

// One accent per entry of `stats`.
const statAccents = ["#34d399", "#22d3ee", "#a78bfa"];

export default function T3Alternative() {
  const { t } = useTranslation();
  const statItems = stats(t);
  const reasonItems = reasons(t);
  const questionItems = questions(t);
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-6xl px-3 sm:px-6">
        <section data-toc={t("toc.t3.hero")} className="relative pb-16 pt-10 text-center md:pt-16">
          <h1 className="relative mx-auto max-w-5xl text-balance text-4xl font-semibold leading-[1.08] tracking-tight text-white sm:text-6xl">
            {t("t3.headingStart")}{" "}
            <br />
            {/* The end of the headline gets the gradient. */}
            <span className="bg-gradient-to-r from-emerald-300 via-cyan-300 to-violet-300 bg-clip-text text-transparent">{t("t3.headingEnd")}</span>
          </h1>
          <p className="relative mx-auto mt-6 max-w-2xl text-lg text-slate-300">{t("t3.intro")}</p>
          <div className="relative mt-8 flex flex-wrap justify-center gap-3">
            <a href={href("/#install")} className="rounded-lg bg-jade-deep px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] ring-1 ring-emerald-400/40 transition hover:bg-emerald-600">{t("t3.switchCta")}</a>
            <a href={REPO} rel="noopener" className="flex items-center gap-2 rounded-lg border border-edge bg-ink/85 px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] transition hover:border-slate-500">
              <GitHubIcon /> {t("t3.viewGithub")}
            </a>
          </div>
        </section>

        <div className="mx-auto grid max-w-4xl gap-3 pb-20 sm:grid-cols-4">
          {statItems.map(([value, label], n) => (
            <Card key={label} accent={statAccents[n]} className={`px-5 py-4 ${n === 0 ? "sm:col-span-2" : "flex flex-col justify-center text-center"}`}>
              {n > 0 && <Crossed />}
              <div className="flex flex-col-reverse">
                <p className="relative mt-1 text-xs text-slate-300">{label}</p>
                <p className={`relative font-semibold tracking-tight text-[var(--accent)] ${n === 0 ? "text-3xl" : "text-5xl"}`}>{value}</p>
              </div>
              {n === 0 && <DownloadBars items={downloads} />}
            </Card>
          ))}
        </div>

        <section data-toc={t("toc.t3.reasons")} className="pb-24" aria-labelledby="reasons">
          <h2 id="reasons" className="text-center text-3xl font-semibold tracking-tight text-white sm:text-4xl">{t("t3.reasonsTitle")}</h2>
          <div className="mt-10 grid gap-5 sm:grid-cols-2 lg:grid-cols-3">
            {reasonItems.map(([title, d], n) => {
              const { Art, accent, span } = reasonStyles[n];
              return (
                <Card key={title} accent={accent} className={`flex flex-col p-7 ${span}`}>
                  <div className="lg:flex-1">
                    <Art />
                  </div>
                  <div className="mt-5 lg:flex-1">
                    <h3 className="text-xl font-semibold text-white">{title}</h3>
                    <p className="mt-2 text-sm leading-relaxed text-slate-300">{d}</p>
                  </div>
                </Card>
              );
            })}
          </div>
          <p className="mx-auto mt-10 max-w-3xl text-center text-sm leading-relaxed text-slate-400">
            {t("t3.rewindLink.text")}{" "}
            <a href={href("/rewind/")} className="font-medium text-jade underline decoration-jade/40 underline-offset-4 hover:text-emerald-300">{t("t3.rewindLink.link")} →</a>
          </p>
          <figure className="mt-14">
            <img src="/app.webp" alt={t("t3.appAlt")} width={2960} height={1620} loading="lazy" className="w-full rounded-2xl border border-emerald-500/40 shadow-[0_30px_120px_-30px_#10b981]" />
          </figure>
        </section>

        <section data-toc={t("toc.t3.compare")} className="pb-20" aria-labelledby="compare">
          <h2 id="compare" className="text-3xl font-semibold tracking-tight text-white">{t("t3.compareTitle")}</h2>
          <div className="mx-auto mt-8 max-w-3xl">
            <SpeedCharts />
          </div>
          <div className="mt-8 overflow-x-auto rounded-2xl border border-edge bg-ink/85">
            <table className="w-full min-w-[40rem] text-left text-sm leading-relaxed">
              <thead className="bg-slab text-white">
                <tr>
                  <td className="w-1/5 p-4" />
                  <th scope="col" className="w-2/5 p-4 font-semibold text-jade">{t("t3.table.xade")}</th>
                  <th scope="col" className="w-2/5 p-4 font-semibold">{t("t3.table.t3")}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-edge">
                {rows(t).map(([topic, xade, t3]) => (
                  <tr key={topic} className="align-top">
                    <th scope="row" className="p-4 font-medium text-white">{topic}</th>
                    <td className="border-x border-emerald-500/30 bg-emerald-500/10 p-4 text-white">
                      <span aria-hidden="true" className="mr-2 text-jade">✓</span>{xade}
                    </td>
                    <td className="p-4 text-slate-400">{t3}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>

        <section data-toc={t("toc.t3.switch")} className="pb-20" aria-labelledby="switch">
          <div className="rounded-3xl border border-edge bg-gradient-to-br from-emerald-950/90 via-slab/90 to-ink/90 p-8 shadow-[0_30px_100px_-40px_#10b981] md:p-12">
            <h2 id="switch" className="text-3xl font-semibold tracking-tight text-white">{t("t3.switchTitle")}</h2>
            <p className="mt-3 max-w-2xl leading-relaxed text-slate-400">{t("t3.switching")}</p>
            <code className="mt-6 block overflow-x-auto whitespace-nowrap rounded-xl border border-edge bg-ink p-4 font-mono text-sm text-emerald-200">$ {INSTALL}</code>
            <code className="mt-3 block overflow-x-auto whitespace-nowrap rounded-xl border border-edge bg-ink p-4 font-mono text-sm text-emerald-200">PS&gt; {INSTALL_WIN}</code>
            <div className="mt-6 flex flex-wrap items-center gap-4">
              <a href={href("/#install")} className="rounded-lg bg-jade-deep px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] ring-1 ring-emerald-400/40 transition hover:bg-emerald-600">{t("t3.switchTo")}</a>
              <span className="text-sm text-slate-400">{t("t3.free")}</span>
            </div>
          </div>
        </section>

        <section data-toc={t("toc.t3.questions")} className="pb-20" aria-labelledby="questions">
          <h2 id="questions" className="text-3xl font-semibold tracking-tight text-white">{t("t3.questionsTitle")}</h2>
          <div className="mt-8 divide-y divide-edge rounded-2xl border border-edge bg-ink/85">
            {questionItems.map(([q, a]) => (
              <article key={q} className="p-6">
                <h3 className="text-lg font-medium text-white">{q}</h3>
                <p className="mt-2 leading-relaxed text-slate-400">{a}</p>
              </article>
            ))}
          </div>
          <script
            type="application/ld+json"
            dangerouslySetInnerHTML={{
              __html: JSON.stringify({
                "@context": "https://schema.org",
                "@type": "FAQPage",
                mainEntity: questionItems.map(([q, a]) => ({ "@type": "Question", name: q, acceptedAnswer: { "@type": "Answer", text: a } })),
              }),
            }}
          />
        </section>

        <section className="pb-20 text-xs leading-relaxed text-slate-400" aria-label={t("t3.sourcesLabel")}>
          <p>
            {t("t3.sourcesNote", { measured, checked })}
          </p>
          <ul className="mt-3 space-y-1">
            {sources(t).map(([label, url]) => (
              <li key={url}><a href={url} rel="noopener nofollow" className="underline hover:text-white">{label}</a></li>
            ))}
          </ul>
        </section>
      </main>
      <Footer />
    </div>
  );
}
