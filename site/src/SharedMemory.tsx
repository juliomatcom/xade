import { useTranslation } from "react-i18next";
import { Footer, Header } from "./Layout";
import Backdrop from "./Backdrop";
import MarkdownBlock from "./MarkdownBlock";
import { commands, exampleFile, questions, rows, sources, steps } from "./memoryContent";
import { href } from "./i18n";

export default function SharedMemory() {
  const { t } = useTranslation();
  const columns = [t("memory.compare.columns.xade"), t("memory.compare.columns.claudeCode"), "claude-mem", "Mem0 / Supermemory (MCP)"];
  const cellKeys = ["xade", "claudeCode", "claudeMem", "mcp"] as const;
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-6xl px-3 sm:px-6">
        <section data-toc={t("toc.memory.hero")} className="relative pb-16 pt-8 text-center md:pb-20 md:pt-12">
          <p className="mb-5 font-mono text-base font-medium uppercase tracking-[0.2em] text-jade sm:text-xl">{t("memory.hero.eyebrow")}</p>
          <h1 className="mx-auto max-w-4xl text-balance text-4xl font-semibold leading-[1.08] tracking-tight text-white sm:text-6xl">
            {t("memory.hero.heading")}
            <br className="hidden sm:inline" />{" "}
            <span className="bg-gradient-to-r from-emerald-300 to-jade-deep bg-clip-text text-transparent">{t("memory.hero.headingAccent")}</span>
          </h1>
          <p className="mx-auto mt-6 max-w-2xl text-lg text-slate-300">{t("memory.hero.intro")}</p>
          <ul aria-label={t("memory.hero.scopes")} className="mt-8 flex flex-wrap justify-center gap-3 font-mono text-xs">
            {[
              ["global.md", t("memory.hero.global")],
              ["workspace.md", t("memory.hero.workspace")],
              ["team.md", t("memory.hero.team")],
            ].map(([file, desc]) => (
              <li key={file} className="flex items-center gap-2 rounded-full border border-jade-deep/50 bg-ink/90 px-4 py-1.5 shadow-[0_10px_28px_-12px_rgb(16_185_129/0.4)]">
                <span className="font-medium text-emerald-200">{file}</span>
                <span className="text-slate-500">·</span>
                <span className="text-slate-400">{desc}</span>
              </li>
            ))}
          </ul>
        </section>

        <section data-toc={t("toc.memory.how")} className="pb-20" aria-labelledby="how">
          <h2 id="how" className="text-3xl font-semibold tracking-tight text-white">{t("memory.how.title")}</h2>
          <dl className="mt-10 grid gap-x-10 divide-y divide-edge border-y border-edge md:grid-cols-2">
            {steps.map((id) => (
              <div key={id} className="py-5">
                <dt className="text-base font-semibold text-white">{t(`memory.how.steps.${id}.title`)}</dt>
                <dd className="mt-1.5 text-sm leading-relaxed text-slate-400">{t(`memory.how.steps.${id}.text`)}</dd>
              </div>
            ))}
          </dl>
          <div className="mt-14 grid items-start gap-8 lg:grid-cols-[1.35fr_1fr]">
            <MarkdownBlock title={t("memory.how.exampleTitle")} code={exampleFile} />
            <dl className="divide-y divide-edge border-t border-edge">
              {commands.map(({ command, id }) => (
                <div key={command} className="py-3">
                  <dt><code className="font-mono text-sm text-emerald-200">{command}</code></dt>
                  <dd className="mt-1 text-sm text-slate-400">{t(`memory.how.commands.${id}`)}</dd>
                </div>
              ))}
            </dl>
          </div>
        </section>

        <section data-toc={t("toc.memory.compare")} className="pb-20" aria-labelledby="compare">
          <h2 id="compare" className="text-3xl font-semibold tracking-tight text-white">{t("memory.compare.title")}</h2>
          <div className="mt-8 overflow-x-auto rounded-2xl border border-edge bg-ink/85 xl:mx-[calc(50%-min(47vw,45rem))]">
            <table className="w-full min-w-[60rem] text-left text-sm leading-snug">
              <thead className="bg-slab text-white">
                <tr>
                  <td className="w-[12%] px-4 py-3" />
                  {columns.map((column, n) => (
                    <th key={column} scope="col" className={`w-[22%] px-4 py-3 font-semibold ${n === 0 ? "text-jade" : ""}`}>{column}</th>
                  ))}
                </tr>
              </thead>
              <tbody className="divide-y divide-edge">
                {rows.map((id) => (
                  <tr key={id} className="align-top">
                    <th scope="row" className="px-4 py-3 font-medium text-white">{t(`memory.compare.rows.${id}.topic`)}</th>
                    {cellKeys.map((cell, n) => (
                      <td key={cell} className={n === 0 ? "border-x border-emerald-500/30 bg-emerald-500/10 px-4 py-3 text-white" : "px-4 py-3 text-slate-400"}>{t(`memory.compare.rows.${id}.${cell}`)}</td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>

        <section data-toc={t("toc.memory.teams")} className="border-t border-edge py-12" aria-labelledby="teams-link">
          <div className="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
            <div>
              <h2 id="teams-link" className="text-xl font-semibold text-white">{t("memory.teamsLink.title")}</h2>
              <p className="mt-1 max-w-2xl text-sm leading-relaxed text-slate-400">{t("memory.teamsLink.body")}</p>
            </div>
            <a href={href("/teams/")} className="shrink-0 text-sm font-medium text-jade underline decoration-jade/40 underline-offset-4 hover:text-emerald-300">{t("memory.teamsLink.link")} →</a>
          </div>
        </section>

        <section data-toc={t("toc.memory.questions")} className="pb-20" aria-labelledby="questions">
          <h2 id="questions" className="text-3xl font-semibold tracking-tight text-white">{t("memory.faq.title")}</h2>
          <div className="mt-8 divide-y divide-edge rounded-2xl border border-edge bg-ink/85">
            {questions.map((id) => (
              <article key={id} className="p-6">
                <h3 className="text-lg font-medium text-white">{t(`memory.faq.items.${id}.q`)}</h3>
                <p className="mt-2 leading-relaxed text-slate-400">{t(`memory.faq.items.${id}.a`)}</p>
              </article>
            ))}
          </div>
          <script
            type="application/ld+json"
            dangerouslySetInnerHTML={{
              __html: JSON.stringify({
                "@context": "https://schema.org",
                "@type": "FAQPage",
                mainEntity: questions.map((id) => ({ "@type": "Question", name: t(`memory.faq.items.${id}.q`), acceptedAnswer: { "@type": "Answer", text: t(`memory.faq.items.${id}.a`) } })),
              }),
            }}
          />
        </section>

        <section className="pb-20 text-xs leading-relaxed text-slate-400" aria-label={t("memory.sources.label")}>
          <p>{t("memory.sources.note")}</p>
          <ul className="mt-3 space-y-1">
            {sources.map(({ id, url }) => (
              <li key={url}><a href={url} rel="noopener nofollow" className="underline hover:text-white">{t(`memory.sources.links.${id}`)}</a></li>
            ))}
          </ul>
        </section>
      </main>
      <Footer />
    </div>
  );
}
