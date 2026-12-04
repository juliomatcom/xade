import Backdrop from "./Backdrop";
import { Footer, GitHubIcon, Header, REPO } from "./Layout";

const pillars: [string, string][] = [
  [
    "Zero telemetry and zero tracking",
    "Xade collects no analytics, no usage metrics, no session counts, and no automatic crash beacons. There is no Xade backend to report to, and this website sets no cookies or third-party tracking scripts.",
  ],
  [
    "Your CLI credentials stay untouched",
    "Xade launches the official agent CLIs you already installed (Claude Code, Codex, Antigravity, OpenCode, Grok, GitHub Copilot) unmodified. It never reads, copies, logs, or transmits your OAuth tokens, API keys, or credential files. Account labels (such as your email or \"API key\") are kept in memory for display only and are never saved or logged.",
  ],
  [
    "100% local storage",
    "Sessions, messages, search indexes, and settings live on your machine in a local SQLite database and settings.json inside your OS data directory (or XADE_DATA_DIR). To import and show existing history, Xade reads supported CLIs' local session files (such as ~/.claude/projects and ~/.claude/sessions); deleting a session in Xade also removes the CLI's underlying copy (such as Claude transcripts or Antigravity conversations).",
  ],
  [
    "No Xade account, no proxy, no billing",
    "There is no sign-up, no subscription, and no token markup. Prompts and code travel directly between your installed vendor CLIs and their model providers under your existing logins and permission rules.",
  ],
  [
    "Manual error reports only",
    "Error and crash reports are never sent automatically. Clicking Copy puts the report and recent log tail on your local clipboard as-is. Clicking Open GitHub issue opens a pre-filled github.com issue URL—with home paths and email addresses redacted—which sends that redacted excerpt to github.com in the URL so you can review it before posting.",
  ],
  [
    "Open source and auditable",
    "Every line of Xade and this site is published under the MIT License on GitHub. You can inspect the code, build from source, and verify every local file access and network call yourself.",
  ],
];

const networkCalls: [string, string][] = [
  [
    "Release check on startup",
    "When Xade starts, it sends one background GET request to api.github.com/repos/juliomatcom/xade/releases/latest with a generic Xade/<version> user agent to check whether a newer release is published. Like any HTTPS request to GitHub, GitHub receives your IP address and the Xade version; no user ID, machine identifier, or workspace data is sent, and failures are silently ignored.",
  ],
  [
    "Your installed agent CLIs",
    "Each CLI you run inside Xade (claude, codex, agy, opencode, grok, copilot) sends your prompts, files, and tool outputs directly to its own model provider. Xade also invokes installed CLIs in the background at startup and periodically—without a prompt—to check login status, list models, and read usage quota, which may contact their providers under each vendor's privacy policy. The commands, tools, and MCP servers an agent runs can also reach the network, according to your CLI settings.",
  ],
  [
    "Browser links, canvases, and inline images",
    "Clicking web links or local .html files in chat opens them in your default browser (local .html files open unsandboxed). Interactive canvases generated in chat open in the browser inside a sandboxed srcdoc document without same-origin access and without a Content Security Policy, so canvas code may load CDN libraries or make requests. Direct http(s) image URLs in assistant replies are fetched by Xade to render inline.",
  ],
  [
    "This website (xade.pro)",
    "xade.pro is a static site hosted on GitHub Pages. GitHub Pages receives standard web request metadata (including visitor IP addresses) to serve the pages. To show the all-time download count in the header (measured by GitHub Releases), your browser makes a read-only GET request to api.github.com/repos/juliomatcom/xade/releases and caches the sum in sessionStorage for 15 minutes; no user identifier is sent. Xade adds no cookies, analytics, or third-party trackers.",
  ],
];

export default function Privacy() {
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-4xl px-3 pb-24 pt-12 sm:px-6 md:pt-16">
        <header className="text-center">
          <p className="text-xs font-semibold uppercase tracking-[0.2em] text-jade">Privacy</p>
          <h1 className="mt-3 text-balance text-4xl font-semibold leading-[1.1] tracking-tight text-white sm:text-5xl">
            Local-first by architecture.
          </h1>
          <p className="mx-auto mt-5 max-w-2xl text-base leading-relaxed text-slate-300 sm:text-lg">
            Xade runs entirely on your machine as a native Rust app. No accounts, no cloud storage, no telemetry, and no proxy between you and your coding agents.
          </p>
          <p className="mt-3 text-xs text-slate-400">Last updated: December 3, 2026</p>
        </header>

        <section className="mt-14" aria-labelledby="guarantees">
          <h2 id="guarantees" className="text-2xl font-semibold tracking-tight text-white">
            How Xade protects your work
          </h2>
          <div className="mt-6 grid gap-5 sm:grid-cols-2">
            {pillars.map(([title, body]) => (
              <article key={title} className="rounded-2xl border border-edge bg-ink/80 p-6">
                <h3 className="text-lg font-semibold text-white">{title}</h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-300">{body}</p>
              </article>
            ))}
          </div>
        </section>

        <section className="mt-16" aria-labelledby="network">
          <h2 id="network" className="text-2xl font-semibold tracking-tight text-white">
            What touches the network
          </h2>
          <p className="mt-2 text-sm leading-relaxed text-slate-400">
            Xade has no servers of its own. These are the network requests Xade and this site make or open.
          </p>
          <div className="mt-6 divide-y divide-edge rounded-2xl border border-edge bg-ink/80">
            {networkCalls.map(([title, body]) => (
              <article key={title} className="p-6">
                <h3 className="text-base font-semibold text-white">{title}</h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-300">{body}</p>
              </article>
            ))}
          </div>
        </section>

        <section className="mt-16 rounded-2xl border border-edge bg-slab/60 p-6 sm:p-8" aria-labelledby="verify">
          <h2 id="verify" className="text-xl font-semibold text-white">
            Verify it yourself
          </h2>
          <p className="mt-2 text-sm leading-relaxed text-slate-300">
            Xade is free and open source under the MIT License. Questions or privacy concerns can be opened directly on GitHub.
          </p>
          <div className="mt-5 flex flex-wrap items-center gap-3">
            <a
              href={REPO}
              rel="noopener"
              className="inline-flex items-center gap-2 rounded-lg border border-edge bg-ink px-4 py-2 text-sm font-medium text-white transition hover:border-slate-500"
            >
              <GitHubIcon className="size-4" /> Inspect the source
            </a>
            <a
              href={`${REPO}/issues`}
              rel="noopener"
              className="inline-flex items-center gap-2 rounded-lg border border-edge px-4 py-2 text-sm font-medium text-slate-300 transition hover:border-slate-500 hover:text-white"
            >
              Report an issue
            </a>
          </div>
        </section>
      </main>
      <Footer />
    </div>
  );
}
