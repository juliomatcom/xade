import { Footer, Header } from "./Layout";
import { clis } from "./Clis";
import Backdrop from "./Backdrop";
import MarkdownBlock from "./MarkdownBlock";
import { columns, docsLink, example, heading, headingAccent, intro, manage, manageTitle, memoryLink, questions, rows, steps, tableTitle } from "./teamsContent";

const scatteredClis = [
  { ...clis.claude, model: "claude-opus-5-5", pos: "md:left-2 md:top-8 lg:left-6", tilt: "-rotate-3" },
  { ...clis.antigravity, model: "gemini-4-neon", pos: "md:right-4 md:top-4 lg:right-10", tilt: "rotate-2" },
  { ...clis.codex, model: "gpt-6.2-sol", pos: "md:left-10 md:bottom-6 lg:left-20", tilt: "rotate-2" },
  { ...clis.opencode, model: "glm-5.3-flash", pos: "md:right-8 md:bottom-8 lg:right-20", tilt: "-rotate-2" },
];

function ScatteredClis() {
  return (
    <ul aria-label="Supported agent CLIs" className="mt-8 flex flex-wrap justify-center gap-3 md:mt-0">
      {scatteredClis.map(({ name, icon, model, pos, tilt }) => (
        <li
          key={name}
          className={`flex items-center gap-2.5 rounded-full border border-jade-deep/50 bg-ink/90 px-3.5 py-2 font-mono text-xs shadow-[0_12px_34px_-12px_rgb(16_185_129/0.45)] backdrop-blur md:absolute ${pos} ${tilt}`}
        >
          <span className="flex size-7 items-center justify-center rounded-full border border-jade-deep/70 bg-slab">
            <img src={icon} alt="" width={16} height={16} className="size-4" />
          </span>
          <span className="text-left leading-tight">
            <span className="block font-medium text-emerald-200">{model}</span>
            <span className="block text-[11px] text-slate-400">{name}</span>
          </span>
        </li>
      ))}
    </ul>
  );
}

function TeamContrastFigure() {
  const layers = [
    ["01", "Your instructions.md", "Goes first on turn 1 — who leads, who builds, who reviews."],
    ["02", "Roster & handles", "Same models, thinking levels and <broadcast> rules in one window."],
    ["03", "Shared memory", "Global, workspace and team memory loaded automatically."],
    ["04", "Your prompt", "Start working right away instead of repeating the setup."],
  ];

  return (
    <figure className="mt-10 overflow-hidden rounded-2xl border border-edge bg-ink/85">
      <div className="grid divide-y divide-edge lg:grid-cols-2 lg:divide-x lg:divide-y-0">
        <div className="p-6 sm:p-8">
          <p className="pb-5 font-mono text-xs uppercase tracking-widest text-slate-500">How most people work today</p>
          <ul className="space-y-4 text-sm leading-relaxed text-slate-400">
            <li className="border-l border-edge pl-4">
              <span className="block font-medium text-slate-200">One window per model</span>
              Trapped in isolated VS Code plugins or terminal tabs, copy-pasting handoffs between them.
            </li>
            <li className="border-l border-edge pl-4">
              <span className="block font-medium text-slate-200">No lasting roles</span>
              Re-picking models and re-explaining who plans, who builds and who reviews on every task.
            </li>
            <li className="border-l border-edge pl-4">
              <span className="block font-medium text-slate-200">Amnesia every session</span>
              Repeating the same test commands, error rules and conventions from scratch.
            </li>
          </ul>
        </div>

        <div className="bg-slab/35 p-6 sm:p-8">
          <p className="pb-5 font-mono text-xs uppercase tracking-widest text-jade">With a Xade Team</p>
          <ol className="divide-y divide-edge/80 border-t border-edge/80">
            {layers.map(([num, title, desc]) => (
              <li key={num} className="flex items-start gap-4 py-3.5 first:pt-3.5 last:pb-0">
                <span className="mt-0.5 font-mono text-xs text-jade">{num}</span>
                <div className="min-w-0 text-sm leading-relaxed">
                  <span className="font-medium text-white">{title}</span>
                  <p className="mt-0.5 text-slate-400">{desc}</p>
                </div>
              </li>
            ))}
          </ol>
        </div>
      </div>
      <figcaption className="border-t border-edge bg-slab/50 px-6 py-3 text-center text-xs text-slate-400">
        Sent once at the start of each new team session · stays in the prompt cache · Auto mode stays per session.
      </figcaption>
    </figure>
  );
}

export default function Teams() {
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-6xl px-3 sm:px-6">
        <section className="relative pb-20 pt-12 text-center md:py-24">
          <p className="mb-5 font-mono text-base font-medium uppercase tracking-[0.2em] text-jade sm:text-xl">Teams</p>
          <h1 className="mx-auto max-w-2xl text-balance text-4xl font-semibold leading-[1.08] tracking-tight text-white sm:text-6xl">
            {heading}{" "}
            <span className="bg-gradient-to-r from-emerald-300 to-jade-deep bg-clip-text text-transparent">{headingAccent}</span>
          </h1>
          <p className="mx-auto mt-6 max-w-xl text-lg text-slate-300">{intro}</p>
          <ScatteredClis />
        </section>

        <section className="pb-20" aria-label="How Teams work">
          <TeamContrastFigure />
          <div className="mt-14 grid items-start gap-8 lg:grid-cols-[1.45fr_1fr]">
            <MarkdownBlock title={example.title} code={example.file} />
            <div>
              <h3 className="text-base font-semibold text-white">{manageTitle}</h3>
              <dl className="mt-3 divide-y divide-edge border-t border-edge">
                {manage.map(([what, how]) => (
                  <div key={what} className="py-3.5">
                    <dt className="text-sm font-medium text-emerald-200">{what}</dt>
                    <dd className="mt-1 text-sm leading-relaxed text-slate-400">{how}</dd>
                  </div>
                ))}
              </dl>
            </div>
          </div>
          <dl className="mt-14 grid gap-x-10 divide-y divide-edge border-y border-edge md:grid-cols-2">
            {steps.map(([title, text]) => (
              <div key={title} className="py-5">
                <dt className="text-base font-semibold text-white">{title}</dt>
                <dd className="mt-1.5 text-sm leading-relaxed text-slate-400">{text}</dd>
              </div>
            ))}
          </dl>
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

        <section className="mb-20 border-y border-edge py-12" aria-labelledby="memory-link">
          <div className="grid items-center gap-10 lg:grid-cols-[1.2fr_1fr]">
            <div>
              <p className="font-mono text-xs uppercase tracking-widest text-jade">Shared Memory</p>
              <h2 id="memory-link" className="mt-2 text-2xl font-semibold tracking-tight text-white">{memoryLink.title}</h2>
              <p className="mt-3 max-w-xl text-sm leading-relaxed text-slate-400">{memoryLink.body}</p>
              <div className="mt-6 flex flex-wrap items-center gap-6 text-sm">
                <a href="/shared-memory/" className="font-medium text-jade underline decoration-jade/40 underline-offset-4 hover:text-emerald-300">{memoryLink.link} →</a>
                <a href={docsLink.url} rel="noopener" className="text-slate-300 underline underline-offset-4 hover:text-white">{docsLink.label}</a>
              </div>
            </div>
            <dl className="divide-y divide-edge border-y border-edge font-mono text-xs">
              {[
                ["global.md", "Every workspace", "4 KB"],
                ["workspace.md", "Current repo", "4 KB"],
                ["team.md", "This team, in any repo", "4 KB"],
              ].map(([file, scope, cap]) => (
                <div key={file} className="flex items-center justify-between gap-4 py-3">
                  <dt className={file === "team.md" ? "font-semibold text-jade" : "text-slate-200"}>{file}</dt>
                  <dd className="flex items-center gap-4 text-slate-400">
                    <span>{scope}</span>
                    <span className="text-slate-500">{cap}</span>
                  </dd>
                </div>
              ))}
            </dl>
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
