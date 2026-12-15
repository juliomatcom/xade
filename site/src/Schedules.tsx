import { useTranslation } from "react-i18next";
import { Footer, GitHubIcon, Header, REPO } from "./Layout";
import Backdrop from "./Backdrop";
import { docsUrl, limits, questions, rows, steps } from "./schedulesContent";
import { href } from "./i18n";

export default function Schedules() {
  const { t } = useTranslation();
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-6xl px-3 sm:px-6">
        <section data-toc={t("toc.schedules.hero")} className="relative pb-16 pt-8 text-center md:pb-20 md:pt-12">
          <p className="mb-5 font-mono text-base font-medium uppercase tracking-[0.2em] text-jade sm:text-xl">{t("schedules.hero.eyebrow")}</p>
          <h1 className="mx-auto max-w-4xl text-balance text-4xl font-semibold leading-[1.08] tracking-tight text-white sm:text-6xl">
            {t("schedules.hero.heading")}{" "}
            <span className="bg-gradient-to-r from-emerald-300 to-jade-deep bg-clip-text text-transparent">{t("schedules.hero.headingAccent")}</span>
          </h1>
          <p className="mx-auto mt-6 max-w-3xl text-balance text-lg text-slate-300">{t("schedules.hero.intro")}</p>
          <div className="mt-8 flex flex-wrap justify-center gap-3">
            <a href={href("/#install")} className="rounded-lg bg-jade-deep px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] ring-1 ring-emerald-400/40 transition hover:bg-emerald-600">{t("schedules.hero.cta")}</a>
            <a href={REPO} rel="noopener" className="flex items-center gap-2 rounded-lg border border-edge bg-ink/85 px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] transition hover:border-slate-500">
              <GitHubIcon /> {t("schedules.hero.github")}
            </a>
          </div>

          <figure className="mx-auto mt-12 max-w-5xl">
            <img src="/schedules.webp" alt={t("schedules.hero.imageAlt")} width={1344} height={756} className="w-full rounded-2xl border border-emerald-500/40 shadow-[0_30px_120px_-30px_#10b981]" />
          </figure>
        </section>

        <section data-toc={t("toc.schedules.how")} className="pb-20" aria-labelledby="how">
          <h2 id="how" className="text-3xl font-semibold tracking-tight text-white">{t("schedules.how.title")}</h2>
          <dl className="mt-10 grid gap-x-10 divide-y divide-edge border-y border-edge md:grid-cols-2">
            {steps.map((id) => (
              <div key={id} className="py-5">
                <dt className="text-base font-semibold text-white">{t(`schedules.how.steps.${id}.title`)}</dt>
                <dd className="mt-1.5 text-sm leading-relaxed text-slate-400">{t(`schedules.how.steps.${id}.text`)}</dd>
              </div>
            ))}
          </dl>
        </section>

        <section data-toc={t("toc.schedules.when")} className="pb-20" aria-labelledby="when">
          <h2 id="when" className="text-3xl font-semibold tracking-tight text-white">{t("schedules.table.title")}</h2>
          <div className="mt-8 overflow-x-auto rounded-2xl border border-edge bg-ink/85">
            <table className="w-full min-w-[36rem] text-left text-sm leading-relaxed">
              <thead className="bg-slab text-white">
                <tr>
                  <th scope="col" className="p-4 font-semibold">{t("schedules.table.situation")}</th>
                  <th scope="col" className="p-4 font-semibold">{t("schedules.table.result")}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-edge">
                {rows.map((id) => (
                  <tr key={id} className="align-top">
                    <th scope="row" className="p-4 font-medium text-white">{t(`schedules.table.rows.${id}.situation`)}</th>
                    <td className="p-4 text-slate-400">{t(`schedules.table.rows.${id}.result`)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>

        <section data-toc={t("toc.schedules.limits")} className="pb-20" aria-labelledby="limits">
          <h2 id="limits" className="text-3xl font-semibold tracking-tight text-white">{t("schedules.limits.title")}</h2>
          <p className="mt-3 max-w-2xl text-slate-400">{t("schedules.limits.intro")}</p>
          <dl className="mt-8 grid gap-x-10 divide-y divide-edge border-y border-edge md:grid-cols-2">
            {limits.map((id) => (
              <div key={id} className="py-5">
                <dt className="text-base font-semibold text-white">{t(`schedules.limits.items.${id}.title`)}</dt>
                <dd className="mt-1.5 text-sm leading-relaxed text-slate-400">{t(`schedules.limits.items.${id}.text`)}</dd>
              </div>
            ))}
          </dl>
          <div className="mt-8 flex flex-wrap items-center gap-6 text-sm">
            <a href={docsUrl} rel="noopener" className="font-medium text-jade underline decoration-jade/40 underline-offset-4 hover:text-emerald-300">{t("schedules.docsLink")} →</a>
            <a href={href("/rewind/")} className="text-slate-300 underline underline-offset-4 hover:text-white">{t("schedules.rewindLink")}</a>
          </div>
        </section>

        <section data-toc={t("toc.schedules.questions")} className="pb-20" aria-labelledby="questions">
          <h2 id="questions" className="text-3xl font-semibold tracking-tight text-white">{t("schedules.faq.title")}</h2>
          <div className="mt-8 divide-y divide-edge rounded-2xl border border-edge bg-ink/85">
            {questions.map((id) => (
              <article key={id} className="p-6">
                <h3 className="text-lg font-medium text-white">{t(`schedules.faq.items.${id}.q`)}</h3>
                <p className="mt-2 leading-relaxed text-slate-400">{t(`schedules.faq.items.${id}.a`)}</p>
              </article>
            ))}
          </div>
          <script
            type="application/ld+json"
            dangerouslySetInnerHTML={{
              __html: JSON.stringify({
                "@context": "https://schema.org",
                "@type": "FAQPage",
                mainEntity: questions.map((id) => ({ "@type": "Question", name: t(`schedules.faq.items.${id}.q`), acceptedAnswer: { "@type": "Answer", text: t(`schedules.faq.items.${id}.a`) } })),
              }),
            }}
          />
        </section>
      </main>
      <Footer />
    </div>
  );
}
