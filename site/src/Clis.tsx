import { useEffect, useState, type CSSProperties } from "react";
import { useTranslation } from "react-i18next";
import { href as localHref } from "./i18n";

// The supported agent CLIs, with the app's own marks (copies of assets/*-symbol.png).
export const clis = {
  claude: { name: "Claude Code", icon: "/cli/claude-code.png" },
  codex: { name: "Codex", icon: "/cli/openai.png" },
  antigravity: { name: "Antigravity", icon: "/cli/antigravity.png" },
  opencode: { name: "OpenCode", icon: "/cli/opencode.png" },
  grok: { name: "Grok", icon: "/cli/grok.png" },
  copilot: { name: "GitHub Copilot", icon: "/cli/copilot.png" },
  local: { name: "Local AI", icon: "/cli/local.svg", href: "/local-ai/" },
};

const SLOT = 48; // icon width plus gap, in px

// `swap` trades two random icons' places every 2.5s; each icon keeps its slot offset as a transform, so it glides.
export function CliRow({ swap = false, delay }: { swap?: boolean; delay?: number }) {
  const { t } = useTranslation();
  const list: { name: string; icon: string; href?: string }[] = Object.values(clis);
  const [slots, setSlots] = useState(() => list.map((_, i) => i)); // slots[icon] = its position
  useEffect(() => {
    if (!swap || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const id = setInterval(() => {
      setSlots((cur) => {
        const a = Math.floor(Math.random() * cur.length);
        let b = Math.floor(Math.random() * (cur.length - 1));
        if (b >= a) b++;
        const next = [...cur];
        [next[a], next[b]] = [next[b], next[a]];
        return next;
      });
    }, 2500);
    return () => clearInterval(id);
  }, [swap]);

  return (
    <ul aria-label={t("home.clis.label")} className={delay === undefined ? "relative mx-auto mt-8 h-7" : "rise relative mx-auto mt-8 h-7"} style={{ width: list.length * SLOT, "--d": `${delay ?? 0}ms` } as CSSProperties}>
      {list.map(({ name, icon, href }, i) => (
        <li key={name} title={name} className="absolute left-0 top-0 flex w-12 justify-center transition-transform duration-700 ease-in-out" style={{ transform: `translateX(${slots[i] * SLOT}px)` }}>
          {href ? (
            <a href={localHref(href)} title={name} className="transition hover:opacity-80">
              <img src={icon} alt={name} width={28} height={28} className="size-7" />
            </a>
          ) : (
            <img src={icon} alt={name} width={28} height={28} className="size-7" />
          )}
        </li>
      ))}
    </ul>
  );
}
