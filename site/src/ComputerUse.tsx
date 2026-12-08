import { useTranslation } from "react-i18next";
import { Footer, GitHubIcon, Header, REPO } from "./Layout";
import Backdrop from "./Backdrop";
import { href } from "./i18n";

const steps = ["enable", "allow", "ask"] as const;

const modes = ["background", "foreground"] as const;

const controls = ["stop", "one", "xade", "sandbox"] as const;

const questions = ["which", "platforms", "see", "stored", "leaves"] as const;

export default function ComputerUse() {
  const { t } = useTranslation();
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-6xl px-3 sm:px-6">
        <section className="relative pb-4 pt-12 text-center md:pb-4 md:pt-24">
          <p className="mb-5 font-mono text-base font-medium uppercase tracking-[0.2em] text-jade sm:text-xl">{t("computerUse.hero.eyebrow")}</p>
          <h1 className="mx-auto max-w-4xl text-balance text-4xl font-semibold leading-[1.08] tracking-tight text-white sm:text-6xl">
            {t("computerUse.hero.heading")}{" "}
            <span className="bg-gradient-to-r from-emerald-300 to-jade-deep bg-clip-text text-transparent">{t("computerUse.hero.headingAccent")}</span>
          </h1>
          <p className="mx-auto mt-6 max-w-3xl text-balance text-lg text-slate-300">{t("computerUse.hero.intro")}</p>
          <div className="mt-8 flex flex-wrap justify-center gap-3">
            <a href={href("/#install")} className="rounded-lg bg-jade-deep px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] ring-1 ring-emerald-400/40 transition hover:bg-emerald-600">{t("computerUse.hero.cta")}</a>
            <a href={REPO} rel="noopener" className="flex items-center gap-2 rounded-lg border border-edge bg-ink/85 px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] transition hover:border-slate-500">
              <GitHubIcon /> {t("computerUse.hero.github")}
            </a>
          </div>
        </section>

        <section className="pb-20 pt-16" aria-labelledby="how">
          <h2 id="how" className="text-3xl font-semibold tracking-tight text-white">{t("computerUse.how.title")}</h2>
          <ol className="mt-8 grid gap-px overflow-hidden rounded-2xl border border-edge bg-edge md:grid-cols-3">
            {steps.map((id, n) => (
              <li key={id} className="bg-ink p-6 sm:p-8">
                <span className="font-mono text-xs text-jade">{`0${n + 1}`}</span>
                <h3 className="mt-2 text-lg font-semibold text-white">{t(`computerUse.how.steps.${id}.title`)}</h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-400">{t(`computerUse.how.steps.${id}.text`)}</p>
              </li>
            ))}
          </ol>
        </section>

        <section className="pb-20" aria-labelledby="modes">
          <h2 id="modes" className="text-3xl font-semibold tracking-tight text-white">{t("computerUse.modes.title")}</h2>
          <div className="mt-8 grid gap-px overflow-hidden rounded-2xl border border-edge bg-edge md:grid-cols-2">
            {modes.map((id) => (
              <article key={id} className="bg-ink p-6 sm:p-8">
                <h3 className="text-xl font-semibold text-white">{t(`computerUse.modes.${id}.title`)}</h3>
                <p className="mt-3 text-sm leading-relaxed text-slate-400">{t(`computerUse.modes.${id}.text`)}</p>
              </article>
            ))}
          </div>
        </section>

        <section className="pb-20" aria-labelledby="control">
          <h2 id="control" className="text-3xl font-semibold tracking-tight text-white">{t("computerUse.control.title")}</h2>
          <dl className="mt-8 grid gap-x-10 divide-y divide-edge border-y border-edge md:grid-cols-2">
            {controls.map((id) => (
              <div key={id} className="py-5">
                <dt className="text-base font-semibold text-white">{t(`computerUse.control.items.${id}.title`)}</dt>
                <dd className="mt-1.5 text-sm leading-relaxed text-slate-400">{t(`computerUse.control.items.${id}.text`)}</dd>
              </div>
            ))}
          </dl>
        </section>

        <section className="pb-20" aria-labelledby="questions">
          <h2 id="questions" className="text-3xl font-semibold tracking-tight text-white">{t("computerUse.faq.title")}</h2>
          <div className="mt-8 divide-y divide-edge rounded-2xl border border-edge bg-ink/85">
            {questions.map((id) => (
              <article key={id} className="p-6">
                <h3 className="text-lg font-medium text-white">{t(`computerUse.faq.items.${id}.q`)}</h3>
                <p className="mt-2 leading-relaxed text-slate-400">{t(`computerUse.faq.items.${id}.a`)}</p>
              </article>
            ))}
          </div>
          <script
            type="application/ld+json"
            dangerouslySetInnerHTML={{
              __html: JSON.stringify({
                "@context": "https://schema.org",
                "@type": "FAQPage",
                mainEntity: questions.map((id) => ({ "@type": "Question", name: t(`computerUse.faq.items.${id}.q`), acceptedAnswer: { "@type": "Answer", text: t(`computerUse.faq.items.${id}.a`) } })),
              }),
            }}
          />
        </section>

        <section className="mb-20 rounded-2xl border border-edge bg-ink/85 px-6 py-12 text-center" aria-labelledby="cta">
          <h2 id="cta" className="text-3xl font-semibold tracking-tight text-white">{t("computerUse.cta.title")}</h2>
          <p className="mx-auto mt-3 max-w-xl text-sm leading-relaxed text-slate-400">{t("computerUse.cta.body")}</p>
          <div className="mt-6 flex flex-wrap justify-center gap-3">
            <a href={href("/#install")} className="rounded-lg bg-jade-deep px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] ring-1 ring-emerald-400/40 transition hover:bg-emerald-600">{t("computerUse.hero.cta")}</a>
            <a href={REPO} rel="noopener" className="flex items-center gap-2 rounded-lg border border-edge bg-ink/85 px-6 py-3 text-sm font-semibold text-white transition hover:border-slate-500">
              <GitHubIcon /> {t("computerUse.hero.github")}
            </a>
          </div>
        </section>
      </main>
      <Footer />
    </div>
  );
}
