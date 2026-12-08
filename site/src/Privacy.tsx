import Backdrop from "./Backdrop";
import { Footer, GitHubIcon, Header, REPO } from "./Layout";
import { useTranslation } from "react-i18next";

const pillars = ["p1", "p2", "p3", "p4", "p5", "p6"] as const;
const networkCalls = ["n1", "n2", "n3", "n4", "n5"] as const;

export default function Privacy() {
  const { t } = useTranslation();
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-4xl px-3 pb-24 pt-12 sm:px-6 md:pt-16">
        <header className="text-center">
          <p className="text-sm font-semibold uppercase tracking-[0.2em] text-jade">{t("privacy.eyebrow")}</p>
          <h1 className="mt-3 text-balance text-4xl font-semibold leading-[1.1] tracking-tight text-white sm:text-5xl">
            {t("privacy.title")}
          </h1>
          <p className="mx-auto mt-5 max-w-2xl text-base leading-relaxed text-slate-300 sm:text-lg">
            {t("privacy.intro")}
          </p>
          <p className="mt-3 text-xs text-slate-400">{t("privacy.updated")}</p>
        </header>

        <section data-toc={t("toc.privacy.guarantees")} className="mt-14" aria-labelledby="guarantees">
          <h2 id="guarantees" className="text-2xl font-semibold tracking-tight text-white">
            {t("privacy.guaranteesTitle")}
          </h2>
          <div className="mt-6 grid gap-5 sm:grid-cols-2">
            {pillars.map((id) => (
              <article key={id} className="rounded-2xl border border-edge bg-ink/80 p-6">
                <h3 className="text-lg font-semibold text-white">{t(`privacy.pillars.${id}.title`)}</h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-300">{t(`privacy.pillars.${id}.body`)}</p>
              </article>
            ))}
          </div>
        </section>

        <section data-toc={t("toc.privacy.network")} className="mt-16" aria-labelledby="network">
          <h2 id="network" className="text-2xl font-semibold tracking-tight text-white">
            {t("privacy.networkTitle")}
          </h2>
          <p className="mt-2 text-sm leading-relaxed text-slate-400">
            {t("privacy.networkIntro")}
          </p>
          <div className="mt-6 divide-y divide-edge rounded-2xl border border-edge bg-ink/80">
            {networkCalls.map((id) => (
              <article key={id} className="p-6">
                <h3 className="text-base font-semibold text-white">{t(`privacy.network.${id}.title`)}</h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-300">{t(`privacy.network.${id}.body`)}</p>
              </article>
            ))}
          </div>
        </section>

        <section data-toc={t("toc.privacy.verify")} className="mt-16 rounded-2xl border border-edge bg-slab/60 p-6 sm:p-8" aria-labelledby="verify">
          <h2 id="verify" className="text-xl font-semibold text-white">
            {t("privacy.verifyTitle")}
          </h2>
          <p className="mt-2 text-sm leading-relaxed text-slate-300">
            {t("privacy.verifyBody")}
          </p>
          <div className="mt-5 flex flex-wrap items-center gap-3">
            <a
              href={REPO}
              rel="noopener"
              className="inline-flex items-center gap-2 rounded-lg border border-edge bg-ink px-4 py-2 text-sm font-medium text-white transition hover:border-slate-500"
            >
              <GitHubIcon className="size-4" /> {t("privacy.inspect")}
            </a>
            <a
              href={`${REPO}/issues`}
              rel="noopener"
              className="inline-flex items-center gap-2 rounded-lg border border-edge px-4 py-2 text-sm font-medium text-slate-300 transition hover:border-slate-500 hover:text-white"
            >
              {t("privacy.report")}
            </a>
          </div>
        </section>
      </main>
      <Footer />
    </div>
  );
}
