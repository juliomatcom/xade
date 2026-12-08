import { Trans, useTranslation } from "react-i18next";
import Backdrop from "./Backdrop";
import { Footer, Header, REPO } from "./Layout";
import { href } from "./i18n";

const sections = ["s1", "s2", "s3", "s4", "s5", "s6"] as const;

export default function Terms() {
  const { t } = useTranslation();
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-4xl px-3 pb-24 pt-12 sm:px-6 md:pt-16">
        <header className="text-center">
          <p className="text-sm font-semibold uppercase tracking-[0.2em] text-jade">{t("terms.eyebrow")}</p>
          <h1 className="mt-3 text-balance text-4xl font-semibold leading-[1.1] tracking-tight text-white sm:text-5xl">
            {t("terms.title")}
          </h1>
          <p className="mx-auto mt-5 max-w-2xl text-base leading-relaxed text-slate-300 sm:text-lg">
            <Trans
              i18nKey="terms.intro"
              components={{ privacy: <a href={href("/privacy/")} className="text-jade underline hover:text-emerald-300" /> }}
            />
          </p>
          <p className="mt-3 text-xs text-slate-400">{t("terms.updated")}</p>
        </header>

        <section className="mt-14 divide-y divide-edge rounded-2xl border border-edge bg-ink/80" aria-label={t("terms.label")}>
          {sections.map((id) => (
            <article key={id} className="p-6">
              <h2 className="text-lg font-semibold text-white">{t(`terms.sections.${id}.title`)}</h2>
              <p className="mt-2 text-sm leading-relaxed text-slate-300">{t(`terms.sections.${id}.body`)}</p>
            </article>
          ))}
        </section>

        <p className="mt-8 text-center text-xs text-slate-400">
          <Trans
            i18nKey="terms.license"
            components={{ license: <a href={`${REPO}/blob/main/LICENSE`} rel="noopener" className="underline hover:text-white" /> }}
          />
        </p>
      </main>
      <Footer />
    </div>
  );
}
