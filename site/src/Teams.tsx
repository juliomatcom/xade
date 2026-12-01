import { Footer, GitHubIcon, Header, REPO } from "./Layout";
import { CliRow } from "./Clis";
import Backdrop from "./Backdrop";
import { columns, docsLink, example, heading, headingAccent, intro, manage, manageTitle, memoryLink, problem, questions, rows, steps, stepsTitle, tableTitle } from "./teamsContent";

function TeamContrastFigure() {
  return (
    <figure className="mt-10 overflow-hidden rounded-2xl border border-edge bg-ink/85">
      <div className="grid divide-y divide-edge lg:grid-cols-2 lg:divide-x lg:divide-y-0">
        <div className="p-6">
          <p className="pb-4 font-mono text-xs uppercase tracking-widest text-slate-500">How most people work today</p>
          <ul className="space-y-3 text-sm leading-relaxed text-slate-400">
            <li className="border-l-2 border-edge pl-3">
              <span className="font-medium text-slate-300">One window per model</span> — trapped in isolated VS Code plugins or terminal tabs, copy-pasting handoffs between them.
            </li>
            <li className="border-l-2 border-edge pl-3">
              <span className="font-medium text-slate-300">No lasting roles</span> — re-picking models and re-explaining who plans, who builds and who reviews on every task.
            </li>
            <li className="border-l-2 border-edge pl-3">
              <span className="font-medium text-slate-300">Amnesia every session</span> — repeating the same test commands, error rules and conventions from scratch.
            </li>
          </ul>
        </div>

        <div className="bg-slab/30 p-6">
          <p className="pb-4 font-mono text-xs uppercase tracking-widest text-jade">With a Xade Team</p>
          <ol className="space-y-2 font-mono text-xs">
            <li className="border-l-2 border-emerald-400 bg-emerald-950/30 px-3 py-2 text-emerald-200">
              <span className="font-semibold">[Team Instructions]</span>
              <span className="ml-2 text-slate-400">your instructions.md first (#opus-1 leads)</span>
            </li>
            <li className="border-l-2 border-cyan-400 bg-cyan-950/30 px-3 py-2 text-cyan-200">
              <span className="font-semibold">[Team Session Instructions]</span>
              <span className="ml-2 text-slate-400">fixed roster handles &amp; &lt;broadcast&gt; rules</span>
            </li>
            <li className="border-l-2 border-violet-400 bg-violet-950/30 px-3 py-2 text-violet-200">
              <span className="font-semibold">[Xade Memory]</span>
              <span className="ml-2 text-slate-400">global + workspace + team memory</span>
            </li>
            <li className="border-l-2 border-slate-500 bg-ink/80 px-3 py-2 text-slate-200">
              <span className="font-semibold">Your first prompt</span>
              <span className="ml-2 text-slate-400">“Ship the checkout flow”</span>
            </li>
          </ol>
        </div>
      </div>
      <figcaption className="border-t border-edge bg-slab/50 px-6 py-3 text-center text-xs text-slate-400">
        Sent once at the start of each new team session (edits reach new sessions) · stays in the prompt cache · Auto mode stays per session.
      </figcaption>
    </figure>
  );
}

export default function Teams() {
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
          <TeamContrastFigure />
          <dl className="mt-12 grid gap-x-10 divide-y divide-edge border-y border-edge md:grid-cols-2">
            {steps.map(([title, text]) => (
              <div key={title} className="py-5">
                <dt className="text-base font-semibold text-white">{title}</dt>
                <dd className="mt-1.5 text-sm leading-relaxed text-slate-400">{text}</dd>
              </div>
            ))}
          </dl>
          <div className="mx-auto mt-12 grid max-w-4xl gap-8 lg:grid-cols-2">
            <figure>
              <figcaption className="text-sm font-semibold text-white">{example.title}</figcaption>
              <pre className="mt-3 whitespace-pre-wrap break-words rounded-xl border border-edge bg-ink/85 p-4 font-mono text-sm leading-relaxed text-emerald-200">{example.file}</pre>
            </figure>
            <div>
              <h3 className="text-sm font-semibold text-white">{manageTitle}</h3>
              <dl className="mt-3 divide-y divide-edge border-t border-edge">
                {manage.map(([what, how]) => (
                  <div key={what} className="py-3">
                    <dt className="text-sm font-medium text-emerald-200">{what}</dt>
                    <dd className="mt-1 text-sm text-slate-400">{how}</dd>
                  </div>
                ))}
              </dl>
            </div>
          </div>
        </section>

        <section className="pb-20" aria-labelledby="keeps">
          <h2 id="keeps" className="text-3xl font-semibold tracking-tight text-white">{tableTitle}</h2>
          <div className="mt-8 overflow-x-auto rounded-2xl border border-edge bg-ink/85">
            <table className="w-full min-w-[36rem] text-left text-sm leading-relaxed">
              <thead className="bg-slab text-white">
                <tr>
                  {columns.map((column) => (
                    <th key={column} scope="col" className="p-4 font-semibold">{column}</th>
                  ))}
                </tr>
              </thead>
              <tbody className="divide-y divide-edge">
                {rows.map(([item, kept, note]) => (
                  <tr key={item} className="align-top">
                    <th scope="row" className="p-4 font-medium text-white">{item}</th>
                    <td className={`p-4 ${kept === "Yes" ? "text-jade" : "text-slate-400"}`}>{kept}</td>
                    <td className="p-4 text-slate-400">{note}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>

        <section className="border-t border-edge py-12" aria-labelledby="memory-link">
          <div className="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
            <div>
              <h2 id="memory-link" className="text-xl font-semibold text-white">{memoryLink.title}</h2>
              <p className="mt-1 max-w-2xl text-sm leading-relaxed text-slate-400">{memoryLink.body}</p>
            </div>
            <div className="flex shrink-0 flex-wrap items-center gap-4 text-sm">
              <a href="/shared-memory/" className="font-medium text-jade underline decoration-jade/40 underline-offset-4 hover:text-emerald-300">{memoryLink.link} →</a>
              <a href={docsLink.url} rel="noopener" className="text-slate-300 underline underline-offset-4 hover:text-white">{docsLink.label}</a>
            </div>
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
      </main>
      <Footer />
    </div>
  );
}
