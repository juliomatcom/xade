import { useEffect, useState } from "react";

// Legal name shown in the footer.
const OWNER = "Julio César Martín Cabrera";
export const REPO = "https://github.com/juliomatcom/xade";
export const RELEASES = `${REPO}/releases/latest`;
export const INSTALL = `curl -fsSL https://raw.githubusercontent.com/juliomatcom/xade/main/scripts/install.sh | sh`;
export const INSTALL_WIN = `irm https://raw.githubusercontent.com/juliomatcom/xade/main/scripts/install.ps1 | iex`;

const RELEASES_API = "https://api.github.com/repos/juliomatcom/xade/releases?per_page=100";
const CACHE_KEY = "xade:release-downloads";
const CACHE_TTL_MS = 15 * 60 * 1000;
const MAX_PAGES = 5;

export function DownloadIcon({ className = "size-4" }: { className?: string }) {
  return (
    <svg viewBox="0 0 16 16" className={className} fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M8 2.5v7.5m0 0-3-3m3 3 3-3M2.5 12.5h11" />
    </svg>
  );
}

function formatDownloads(n: number): string {
  if (n < 50) return `${n}`;
  if (n < 1000) return `${Math.floor(n / 50) * 50}+`;
  if (n < 1_000_000) {
    const k = Math.floor(n / 100) / 10;
    return `${Number.isInteger(k) ? k : k.toFixed(1)}k`;
  }
  const m = Math.floor(n / 100_000) / 10;
  return `${Number.isInteger(m) ? m : m.toFixed(1)}m`;
}

function nextPageUrl(link: string | null): string | null {
  if (!link) return null;
  const match = link.match(/<([^>]+)>;\s*rel="next"/);
  return match ? match[1] : null;
}

function useReleaseDownloads(): number | null {
  const [total, setTotal] = useState<number | null>(null);

  useEffect(() => {
    try {
      const raw = sessionStorage.getItem(CACHE_KEY);
      if (raw) {
        const cached = JSON.parse(raw) as { total?: unknown; ts?: unknown };
        if (typeof cached.total === "number" && typeof cached.ts === "number" && Date.now() - cached.ts < CACHE_TTL_MS) {
          setTotal(cached.total);
          return;
        }
      }
    } catch {
      // sessionStorage may be unavailable; continue without cache.
    }

    const controller = new AbortController();
    (async () => {
      try {
        let url: string | null = RELEASES_API;
        let sum = 0;
        for (let page = 0; page < MAX_PAGES && url; page++) {
          const res = await fetch(url, {
            signal: controller.signal,
            headers: { Accept: "application/vnd.github+json" },
          });
          if (!res.ok) return;
          const releases = (await res.json()) as Array<{ assets?: Array<{ download_count?: number }> }>;
          for (const rel of releases) {
            for (const asset of rel.assets ?? []) {
              if (typeof asset.download_count === "number") sum += asset.download_count;
            }
          }
          url = nextPageUrl(res.headers.get("Link"));
        }
        setTotal(sum);
        try {
          sessionStorage.setItem(CACHE_KEY, JSON.stringify({ total: sum, ts: Date.now() }));
        } catch {
          // Ignore storage quota / privacy mode errors.
        }
      } catch {
        // Non-blocking: silently omit the count if offline or rate-limited.
      }
    })();

    return () => controller.abort();
  }, []);

  return total;
}

export function GitHubIcon({ className = "size-5" }: { className?: string }) {
  return (
    <svg viewBox="0 0 16 16" className={className} fill="currentColor" aria-hidden="true">
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27s1.36.09 2 .27c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8z" />
    </svg>
  );
}

// `href` defaults to rust-lang.org; the header points it at the home page's Powered by Rust section.
function RustBadge({ className, logo, href }: { className: string; logo?: string; href?: string }) {
  return (
    <a href={href ?? "https://www.rust-lang.org"} {...(href ? {} : { rel: "noopener" })} title="Powered by Rust" className={`items-center gap-2 text-xs font-medium text-slate-400 transition hover:text-white ${className}`}>
      {/* The official logo is black, so it is inverted for the dark background. */}
      {logo && <img src="/rust-logo.svg" alt="" width={144} height={144} className={`invert ${logo}`} />}
      <span className="whitespace-nowrap">Powered by Rust</span>
    </a>
  );
}

export function Header() {
  const downloads = useReleaseDownloads();
  return (
    <header className="sticky top-0 z-50 border-b border-edge/60 bg-ink/70 backdrop-blur-md">
      <div className="mx-auto flex max-w-6xl items-center justify-between px-6 py-4">
      <div className="flex items-center gap-4">
        <a href="/" className="flex items-center gap-2.5 text-lg font-semibold text-white">
          <img src="/favicon.svg" alt="Xade logo" width={28} height={28} className="size-7" /> Xade
        </a>
        <RustBadge href="/#powered-by-rust" className="hidden border-l border-edge pl-4 sm:flex" />
      </div>
      <nav aria-label="Main" className="flex items-center gap-5 text-sm font-medium text-white">
        <a href="/teams/" className="hidden transition hover:text-jade md:inline">Teams</a>
        <a href="/#why" className="hidden transition hover:text-jade sm:inline">Why Xade</a>
        <a href="/#install" className="transition hover:text-jade">Install</a>
        <a
          href="/#download"
          title={downloads !== null ? "All-time release downloads (measured by GitHub)" : "Download Xade"}
          className="flex items-center gap-2 rounded-lg border border-edge px-3 py-1.5 text-white transition hover:border-slate-500"
        >
          <DownloadIcon className="size-4 text-jade" />
          <span>Download</span>
          {downloads !== null && (
            <span className="border-l border-edge pl-2 font-mono text-xs tabular-nums text-slate-300">
              {formatDownloads(downloads)}
            </span>
          )}
        </a>
      </nav>
      </div>
    </header>
  );
}

export function Footer() {
  return (
    <footer className="relative border-t border-edge bg-ink/80">
      <div className="mx-auto max-w-6xl px-6 py-14">
        <div className="grid gap-10 sm:grid-cols-2 lg:grid-cols-5">
          <div className="lg:col-span-2">
            <a href="/" className="flex items-center gap-2.5 text-lg font-semibold text-white">
              <img src="/favicon.svg" alt="" width={28} height={28} className="size-7" /> Xade
            </a>
            <p className="mt-4 max-w-sm text-sm leading-relaxed text-slate-400">
              Kill the handoff.md. A team of coding agents in one window. Native Rust, free and open source.
            </p>
            <a href={REPO} rel="noopener" className="mt-5 inline-flex items-center gap-2 rounded-lg border border-edge px-4 py-2 text-sm font-medium text-white transition hover:border-slate-500">
              <GitHubIcon className="size-4" /> View on GitHub
            </a>
          </div>
          <RustBadge className="flex flex-col self-start justify-self-start lg:justify-self-center" logo="-mt-2 size-20" />
          <nav aria-label="Product">
            <h2 className="text-sm font-semibold text-white">Product</h2>
            <ul className="mt-4 space-y-3 text-sm text-slate-400">
              <li><a href="/teams/" className="hover:text-white">Teams</a></li>
              <li><a href="/shared-memory/" className="hover:text-white">Shared Memory</a></li>
              <li><a href="/#why" className="hover:text-white">Why Xade</a></li>
              <li><a href="/#install" className="hover:text-white">Install</a></li>
              <li><a href="/#faq" className="hover:text-white">FAQ</a></li>
              <li><a href="/t3-code-alternative/" className="hover:text-white">T3 Code alternative</a></li>
            </ul>
          </nav>
          <nav aria-label="Project">
            <h2 className="text-sm font-semibold text-white">Project</h2>
            <ul className="mt-4 space-y-3 text-sm text-slate-400">
              <li><a href={REPO} rel="noopener" className="hover:text-white">GitHub</a></li>
              <li><a href={RELEASES} rel="noopener" className="hover:text-white">Releases</a></li>
              <li><a href={`${REPO}/issues`} rel="noopener" className="hover:text-white">Report an issue</a></li>
              <li><a href="/privacy/" className="hover:text-white">Privacy</a></li>
              <li><a href="/terms/" className="hover:text-white">Terms</a></li>
              <li><a href={`${REPO}/blob/main/LICENSE`} rel="noopener" className="hover:text-white">MIT License</a></li>
            </ul>
          </nav>
        </div>
        <div className="mt-12 space-y-2 border-t border-edge pt-8 text-xs leading-relaxed text-slate-400">
          <p>© {new Date().getFullYear()} {OWNER}. All rights reserved.</p>
          <p>
            The Xade source code is released under the <a href={`${REPO}/blob/main/LICENSE`} rel="noopener" className="underline hover:text-white">MIT License</a>. Xade and the Xade logo are trademarks of {OWNER}; the license does not grant rights to the name or logo.
          </p>
        </div>
      </div>
    </footer>
  );
}
