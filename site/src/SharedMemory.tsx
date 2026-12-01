import { Footer, GitHubIcon, Header, REPO } from "./Layout";
import { CliRow } from "./Clis";
import Backdrop from "./Backdrop";
import { Card } from "./T3Art";
import { fromMemory } from "./teamsContent";
import { checked, columns, commands, comparisonTitle, disclaimer, example, heading, headingAccent, intro, problem, questions, rows, sources, steps, stepsTitle } from "./memoryContent";

// One accent per entry of `steps`.
const stepAccents = ["#34d399", "#22d3ee", "#a78bfa", "#fbbf24", "#f472b6", "#60a5fa"];

export default function SharedMemory() {
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-6xl px-6">
        <section className="relative pb-16 pt-10 text-center md:pt-16">
          <h1 className="mx-auto max-w-3xl text-balance text-4xl font-semibold leading-[1.08] tracking-tight text-white sm:text-6xl">
            {heading}{" "}
            <span className="bg-gradient-to-r from-emerald-300 via-cyan-300 to-violet-300 bg-clip-text text-transparent">{headingAccent}</span>
          </h1>
          <p className="mx-auto mt-6 max-w-2xl text-lg text-slate-300">{intro}</p>
          <div className="mt-8 flex flex-wrap justify-center gap-3">
            <a href="/#install" className="rounded-lg bg-jade px-6 py-3 text-sm font-semibold text-ink shadow-[0_0_40px_-6px_#10b981] transition hover:scale-105 hover:bg-emerald-300">Install Xade</a>
            <a href={REPO} rel="noopener" className="flex items-center gap-2 rounded-lg border border-edge bg-ink/70 px-6 py-3 text-sm font-semibold text-white transition hover:scale-105 hover:border-slate-500">
              <GitHubIcon /> Star on GitHub
            </a>
          </div>
          <CliRow />
        </section>

        <section className="mx-auto max-w-3xl pb-20 text-center" aria-labelledby="problem">
          <h2 id="problem" className="text-3xl font-semibold tracking-tight text-white sm:text-4xl">{problem.title}</h2>
          <p className="mt-4 leading-relaxed text-slate-300">{problem.body}</p>
        </section>

        <section className="pb-20" aria-labelledby="how">
          <h2 id="how" className="text-center text-3xl font-semibold tracking-tight text-white sm:text-4xl">{stepsTitle}</h2>
          <div className="mt-10 grid gap-5 sm:grid-cols-2 lg:grid-cols-3">
            {steps.map(([title, text], n) => (
              <Card key={title} accent={stepAccents[n % stepAccents.length]} className="p-7">
                <h3 className="text-xl font-semibold text-white">{title}</h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-300">{text}</p>
              </Card>
            ))}
          </div>
          <div className="mx-auto mt-10 grid max-w-4xl gap-5 lg:grid-cols-2">
            <figure className="rounded-2xl border border-edge bg-ink/85 p-6">
              <figcaption className="text-sm font-semibold text-white">{example.title}</figcaption>
              <pre className="mt-4 whitespace-pre-wrap break-words rounded-xl border border-edge bg-ink p-4 font-mono text-sm leading-relaxed text-emerald-200">{example.file}</pre>
            </figure>
            <dl className="rounded-2xl border border-edge bg-ink/85 p-6">
              {commands.map(([command, meaning]) => (
                <div key={command} className="border-b border-edge py-3 first:pt-0 last:border-b-0 last:pb-0">
                  <dt><code className="font-mono text-sm text-emerald-200">{command}</code></dt>
                  <dd className="mt-1 text-sm text-slate-400">{meaning}</dd>
                </div>
              ))}
            </dl>
          </div>
        </section>

        <section className="pb-20" aria-labelledby="compare">
          <h2 id="compare" className="text-3xl font-semibold tracking-tight text-white">{comparisonTitle}</h2>
          <div className="mt-8 overflow-x-auto rounded-2xl border border-edge bg-ink/85">
            <table className="w-full min-w-[60rem] text-left text-sm leading-relaxed">
              <thead className="bg-slab text-white">
                <tr>
                  <td className="w-[12%] p-4" />
                  {columns.map((column, n) => (
                    <th key={column} scope="col" className={`w-[22%] p-4 font-semibold ${n === 0 ? "text-jade" : ""}`}>{column}</th>
                  ))}
                </tr>
              </thead>
              <tbody className="divide-y divide-edge">
                {rows.map(([topic, ...cells]) => (
                  <tr key={topic} className="align-top">
                    <th scope="row" className="p-4 font-medium text-white">{topic}</th>
                    {cells.map((cell, n) => (
                      <td key={columns[n]} className={n === 0 ? "border-x border-emerald-500/30 bg-emerald-500/10 p-4 text-white" : "p-4 text-slate-400"}>{cell}</td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>

        <section className="pb-20" aria-labelledby="teams-link">
          <div className="rounded-3xl border border-edge bg-gradient-to-br from-emerald-950/90 via-slab/90 to-ink/90 p-8 md:p-12">
            <h2 id="teams-link" className="text-3xl font-semibold tracking-tight text-white">{fromMemory.title}</h2>
            <p className="mt-3 max-w-2xl leading-relaxed text-slate-300">{fromMemory.body}</p>
            <a href="/teams/" className="mt-6 inline-block rounded-lg bg-jade px-6 py-3 text-sm font-semibold text-ink transition hover:bg-emerald-300">{fromMemory.link}</a>
          </div>
        </section>

        <section className="pb-20" aria-labelledby="questions">
          <h2 id="questions" className="text-3xl font-semibold tracking-tight text-white">Common questions</h2>
          <div className="mt-8 divide-y divide-edge rounded-2xl border border-edge bg-ink/85">
            {questions.map(([q, a]) => (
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
                mainEntity: questions.map(([q, a]) => ({ "@type": "Question", name: q, acceptedAnswer: { "@type": "Answer", text: a } })),
              }),
            }}
          />
        </section>

        <section className="pb-20 text-xs leading-relaxed text-slate-400" aria-label="Sources">
          <p>
            Details of other products were checked on {checked}. {disclaimer}
          </p>
          <ul className="mt-3 space-y-1">
            {sources.map(([label, url]) => (
              <li key={url}><a href={url} rel="noopener nofollow" className="underline hover:text-white">{label}</a></li>
            ))}
          </ul>
        </section>
      </main>
      <Footer />
    </div>
  );
}
