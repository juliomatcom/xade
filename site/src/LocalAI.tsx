import { Footer, GitHubIcon, Header, REPO } from "./Layout";
import Backdrop from "./Backdrop";
import { href } from "./i18n";

const heading = "Models and agents";
const headingAccent = "100% local";
const intro =
  "Run both the coding agent and the open-weight model directly on your own hardware. Open Local models, pick a compatible GGUF and click Install. No cloud API, no API keys, no terminal commands and no JSON config.";

const steps: [num: string, title: string, text: string][] = [
  ["01", "Open Local models", "Open Local models… in Xade. It lists a curated set of open-weight coding models, such as Qwen and GLM, and shows how each one fits your computer."],
  ["02", "Click Install", "Xade downloads the model and installs llama.cpp's llama-server and OpenCode itself, checking the checksum of each download. You do not run a command or edit a config file."],
  ["03", "Start coding", "Start a Local session like any other. The agent runs on your computer, and its tool calls, permissions and diff review work as they do with every other agent in Xade."],
];

const fits: [state: string, tone: string, text: string][] = [
  ["Compatible", "text-jade", "The model should run comfortably on your hardware."],
  ["Slower", "text-amber-300", "It runs with partial offload or on the CPU, so it is slower."],
  ["Too large", "text-slate-400", "The model is larger than your hardware can hold."],
];

const hardware = ["Apple Silicon", "NVIDIA", "AMD", "CPU"];

const questions: [string, string][] = [
  ["What is Local AI in Xade?", "Local AI lets Xade run a coding agent on open-weight models that you download and run on your own computer. Xade installs and checks what it needs, so there are no API keys, terminal commands or JSON config to set up."],
  ["Does my code leave my computer?", "No. Local models run on your machine. The only network use is downloading Xade's tools from GitHub and models from Hugging Face."],
  ["Which models can I run?", "Xade lists a curated set of open-weight coding models, such as Qwen and GLM, and you can paste any Hugging Face owner/repo or URL to install any GGUF model."],
  ["How do I know a model will run on my computer?", "Xade detects Apple Silicon, NVIDIA, AMD or CPU hardware and marks each model as Compatible, Slower or Too large."],
  ["Can I use Local and cloud agents together?", "Yes. Local is one more agent in Xade, so you can mix it with Claude Code, Codex, OpenCode, Antigravity, Grok and GitHub Copilot, including in a Team or a Multi-Session."],
  ["Which platforms does Local AI support?", "macOS (Apple Silicon), Linux and Windows (x64). One local model runs at a time."],
];

export default function LocalAI() {
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-6xl px-3 sm:px-6">
        <section className="relative pb-4 pt-12 text-center md:pb-4 md:pt-24">
          <p className="mb-5 font-mono text-base font-medium uppercase tracking-[0.2em] text-jade sm:text-xl">Local AI</p>
          <h1 className="mx-auto max-w-4xl text-balance text-4xl font-semibold leading-[1.08] tracking-tight text-white sm:text-6xl">
            {heading}{" "}
            <span className="bg-gradient-to-r from-emerald-300 to-jade-deep bg-clip-text text-transparent">{headingAccent}</span>
          </h1>
          <p className="mx-auto mt-6 max-w-5xl text-balance text-lg text-slate-300">{intro}</p>
          <div className="mt-8 flex flex-wrap justify-center gap-3">
            <a href={href("/#install")} className="rounded-lg bg-jade-deep px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] ring-1 ring-emerald-400/40 transition hover:bg-emerald-600">Run local models</a>
            <a href={REPO} rel="noopener" className="flex items-center gap-2 rounded-lg border border-edge bg-ink/85 px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] transition hover:border-slate-500">
              <GitHubIcon /> View on GitHub
            </a>
          </div>
        </section>

        <section className="pb-20" aria-labelledby="how">
          <h2 id="how" className="text-3xl font-semibold tracking-tight text-white">How it works</h2>
          <ol className="mt-8 grid gap-px overflow-hidden rounded-2xl border border-edge bg-edge md:grid-cols-3">
            {steps.map(([num, title, text]) => (
              <li key={num} className="bg-ink p-6 sm:p-8">
                <span className="font-mono text-xs text-jade">{num}</span>
                <h3 className="mt-2 text-lg font-semibold text-white">{title}</h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-400">{text}</p>
              </li>
            ))}
          </ol>
        </section>

        <section className="pb-20" aria-labelledby="hardware">
          <div className="grid items-start gap-10 lg:grid-cols-2">
            <div>
              <p className="font-mono text-xs uppercase tracking-widest text-jade">Hardware matching</p>
              <h2 id="hardware" className="mt-2 text-3xl font-semibold tracking-tight text-white">Models that fit your computer</h2>
              <p className="mt-3 text-sm leading-relaxed text-slate-400">
                Xade detects your hardware and marks every model in the list, so you pick one that runs well before you download it.
              </p>
              <ul aria-label="Detected hardware" className="mt-5 flex flex-wrap gap-2 font-mono text-xs">
                {hardware.map((h) => (
                  <li key={h} className="rounded-md border border-edge bg-ink/85 px-3 py-1.5 text-slate-300">{h}</li>
                ))}
              </ul>
            </div>
            <dl className="divide-y divide-edge rounded-2xl border border-edge bg-ink/85">
              {fits.map(([state, tone, text]) => (
                <div key={state} className="flex items-baseline justify-between gap-6 p-5">
                  <dt className={`font-mono text-sm font-semibold ${tone}`}>{state}</dt>
                  <dd className="text-right text-sm text-slate-400">{text}</dd>
                </div>
              ))}
            </dl>
          </div>
        </section>

        <section className="mb-20 border-y border-edge py-12" aria-labelledby="gguf">
          <div className="grid items-center gap-10 lg:grid-cols-[1.2fr_1fr]">
            <div>
              <p className="font-mono text-xs uppercase tracking-widest text-jade">Any Hugging Face GGUF</p>
              <h2 id="gguf" className="mt-2 text-2xl font-semibold tracking-tight text-white">Paste a repo, install any GGUF</h2>
              <p className="mt-3 max-w-xl text-sm leading-relaxed text-slate-400">
                Beyond the curated list, paste any Hugging Face owner/repo or URL. Xade filters out files that are not models and groups split files, so you install one model with one click.
              </p>
            </div>
            <dl className="divide-y divide-edge border-y border-edge font-mono text-xs">
              {[
                ["owner/repo", "A Hugging Face repo"],
                ["https://huggingface.co/…", "A Hugging Face URL"],
              ].map(([what, note]) => (
                <div key={what} className="flex items-center justify-between gap-4 py-3">
                  <dt className="text-jade">{what}</dt>
                  <dd className="text-slate-400">{note}</dd>
                </div>
              ))}
            </dl>
          </div>
        </section>

        <section className="pb-20" aria-labelledby="hybrid">
          <div className="grid gap-px overflow-hidden rounded-2xl border border-edge bg-edge md:grid-cols-2">
            <article className="bg-ink p-6 sm:p-8">
              <p className="font-mono text-xs uppercase tracking-widest text-jade">Local and cloud together</p>
              <h2 id="hybrid" className="mt-2 text-2xl font-semibold tracking-tight text-white">Mix local and cloud agents</h2>
              <p className="mt-3 text-sm leading-relaxed text-slate-400">
                Local is one more agent next to Claude Code, Codex, OpenCode, Antigravity, Grok and GitHub Copilot. Use it in a single session, or put local and cloud agents in the same Team or Multi-Session.
              </p>
              <p className="mt-4 text-sm">
                <a href={href("/teams/")} className="font-medium text-jade underline decoration-jade/40 underline-offset-4 hover:text-emerald-300">Saved Teams →</a>
              </p>
            </article>
            <article className="bg-ink p-6 sm:p-8">
              <p className="font-mono text-xs uppercase tracking-widest text-jade">Private</p>
              <h2 className="mt-2 text-2xl font-semibold tracking-tight text-white">Runs on your machine</h2>
              <p className="mt-3 text-sm leading-relaxed text-slate-400">
                Local models run on your computer, so your prompts and code stay there. The only network use is downloading Xade's tools from GitHub and models from Hugging Face.
              </p>
            </article>
          </div>
        </section>

        <section className="pb-20" aria-labelledby="limits">
          <h2 id="limits" className="text-3xl font-semibold tracking-tight text-white">Good to know</h2>
          <dl className="mt-8 grid gap-x-10 divide-y divide-edge border-y border-edge md:grid-cols-2">
            {[
              ["One local model at a time", "Xade runs one local model at once. Use cloud agents next to it for the rest of a team."],
              ["Platforms", "macOS (Apple Silicon), Linux and Windows (x64)."],
              ["Same safety as other agents", "Local sessions use Xade's normal tool calls, permissions and diff review."],
              ["Your hardware sets the limit", "Bigger models need more memory. Fits, Tight and Too large tell you before you download."],
            ].map(([title, text]) => (
              <div key={title} className="py-5">
                <dt className="text-base font-semibold text-white">{title}</dt>
                <dd className="mt-1.5 text-sm leading-relaxed text-slate-400">{text}</dd>
              </div>
            ))}
          </dl>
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

        <section className="mb-20 rounded-2xl border border-edge bg-ink/85 px-6 py-12 text-center" aria-labelledby="cta">
          <h2 id="cta" className="text-3xl font-semibold tracking-tight text-white">Try a local agent in Xade</h2>
          <p className="mx-auto mt-3 max-w-xl text-sm leading-relaxed text-slate-400">Install Xade, open Local models… and install a model that fits your computer.</p>
          <div className="mt-6 flex flex-wrap justify-center gap-3">
            <a href={href("/#install")} className="rounded-lg bg-jade-deep px-6 py-3 text-sm font-semibold text-white shadow-[0_6px_22px_rgb(0_0_0/0.65)] ring-1 ring-emerald-400/40 transition hover:bg-emerald-600">Run local models</a>
            <a href={REPO} rel="noopener" className="flex items-center gap-2 rounded-lg border border-edge bg-ink/85 px-6 py-3 text-sm font-semibold text-white transition hover:border-slate-500">
              <GitHubIcon /> View on GitHub
            </a>
          </div>
        </section>
      </main>
      <Footer />
    </div>
  );
}
