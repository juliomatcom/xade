import Backdrop from "./Backdrop";
import { Footer, Header } from "./Layout";
import { useTranslation } from "react-i18next";

export default function Newsletter() {
  const { t } = useTranslation();
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-4xl px-3 pb-24 pt-12 sm:px-6 md:pt-16">
        <header className="text-center">
          <p className="text-xs font-semibold uppercase tracking-[0.2em] text-jade">{t("newsletter.eyebrow")}</p>
          <h1 className="mt-3 text-balance text-4xl font-semibold leading-[1.1] tracking-tight text-white sm:text-5xl">
            {t("newsletter.title")}
          </h1>
          <p className="mt-5 text-base leading-relaxed text-slate-300 sm:text-lg">{t("newsletter.intro")}</p>
          <p className="mt-2 text-sm font-medium text-white">{t("newsletter.englishOnly")}</p>
        </header>

        {/* The app's Remote Relay button links here; the margin clears the sticky header. */}
        <section id="remote-relay" className="mx-auto mt-10 max-w-2xl scroll-mt-24 rounded-2xl border border-edge bg-slab/60 p-6" aria-labelledby="relay-title">
          <p className="text-xs font-semibold uppercase tracking-[0.2em] text-jade">{t("newsletter.relay.badge")}</p>
          <h2 id="relay-title" className="mt-2 text-xl font-semibold text-white">{t("newsletter.relay.title")}</h2>
          <p className="mt-2 text-sm leading-relaxed text-slate-300">{t("newsletter.relay.body")}</p>
          <p className="mt-2 text-sm leading-relaxed text-slate-300">{t("newsletter.relay.join")}</p>
        </section>

        <div className="mx-auto mt-6 max-w-2xl rounded-2xl border border-edge bg-ink px-2 py-4">
          <iframe src="/newsletter-form.html" title={t("newsletter.formTitle")} className="block h-96 w-full border-0" />
        </div>
      </main>
      <Footer />
    </div>
  );
}
