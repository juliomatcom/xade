import Backdrop from "./Backdrop";
import { Footer, Header, REPO } from "./Layout";
import { href } from "./i18n";

const sections: [string, string][] = [
  [
    "Open-source license",
    "The Xade source code is licensed under the MIT License. You are free to use, copy, modify, merge, publish, and distribute the software. Copies must include the copyright and permission notice from LICENSE. Nothing on this page limits the rights granted by the MIT License.",
  ],
  [
    "Trademarks",
    "Xade and the Xade logo are trademarks of Julio César Martín Cabrera. The MIT License covers the source code only and does not grant rights to use the Xade name or logo to imply endorsement or official status.",
  ],
  [
    "Third-party CLIs and model providers",
    "Xade is a local desktop interface that runs external agent CLIs you install separately (such as Claude Code, Codex, Antigravity, OpenCode, Grok, and GitHub Copilot). Your use of those CLIs, models, and accounts is governed solely by your agreements with their respective providers. Xade is independent and is not affiliated with or endorsed by those vendors.",
  ],
  [
    "Your responsibility when running agents",
    "Coding agents can edit files and execute commands on your machine. You are solely responsible for reviewing changes and commands—especially when Auto mode is enabled—before approving, running, or publishing them.",
  ],
  [
    "No warranty and limitation of liability",
    "Xade and xade.pro are provided \"as is\", without warranty of any kind, express or implied, including warranties of merchantability, fitness for a particular purpose, and non-infringement. To the maximum extent permitted by law, the author and contributors are not liable for any claim, damages, or other liability arising from your use of the software or website.",
  ],
  [
    "Changes and contact",
    "These terms may be updated as the project evolves; the latest version is always published on this page. For questions or notices, open an issue on GitHub.",
  ],
];

export default function Terms() {
  return (
    <div className="relative overflow-x-clip">
      <Backdrop />
      <Header />
      <main className="relative mx-auto max-w-4xl px-3 pb-24 pt-12 sm:px-6 md:pt-16">
        <header className="text-center">
          <p className="text-xs font-semibold uppercase tracking-[0.2em] text-jade">Terms of Service</p>
          <h1 className="mt-3 text-balance text-4xl font-semibold leading-[1.1] tracking-tight text-white sm:text-5xl">
            Simple terms for open-source software.
          </h1>
          <p className="mx-auto mt-5 max-w-2xl text-base leading-relaxed text-slate-300 sm:text-lg">
            These terms cover xade.pro and general notices for Xade without limiting your rights under the MIT License. For how data and network requests are handled, see the{" "}
            <a href={href("/privacy/")} className="text-jade underline hover:text-emerald-300">
              Privacy page
            </a>
            .
          </p>
          <p className="mt-3 text-xs text-slate-400">Last updated: December 1, 2026</p>
        </header>

        <section className="mt-14 divide-y divide-edge rounded-2xl border border-edge bg-ink/80" aria-label="Terms">
          {sections.map(([title, body]) => (
            <article key={title} className="p-6">
              <h2 className="text-lg font-semibold text-white">{title}</h2>
              <p className="mt-2 text-sm leading-relaxed text-slate-300">{body}</p>
            </article>
          ))}
        </section>

        <p className="mt-8 text-center text-xs text-slate-400">
          Full license text:{" "}
          <a href={`${REPO}/blob/main/LICENSE`} rel="noopener" className="underline hover:text-white">
            MIT License on GitHub
          </a>
        </p>
      </main>
      <Footer />
    </div>
  );
}
