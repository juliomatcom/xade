import { useEffect, useState } from "react";

type Entry = { id: string; label: string };

function collectEntries(): Entry[] {
  const main = document.querySelector("main");
  if (!main) return [];
  const sections = Array.from(main.querySelectorAll<HTMLElement>(":scope > section"));
  const entries: Entry[] = [];
  sections.forEach((sec, idx) => {
    const heading = sec.querySelector<HTMLElement>("h1, h2");
    if (!heading) return;
    const raw = (sec.dataset.toc ?? heading.dataset.toc ?? heading.textContent ?? "").replace(/\s+/g, " ").trim();
    if (!raw) return;
    let id = sec.id || heading.id;
    if (!id) {
      id = `section-${idx + 1}`;
      sec.id = id;
    }
    if (!sec.classList.contains("scroll-mt-24") && !heading.classList.contains("scroll-mt-24")) {
      sec.classList.add("scroll-mt-24");
    }
    entries.push({ id, label: raw });
  });
  return entries;
}

export default function PageToc() {
  const [entries, setEntries] = useState<Entry[]>([]);
  const [active, setActive] = useState<string>("");

  useEffect(() => {
    const list = collectEntries();
    setEntries(list);
    document.body.classList.toggle("has-toc", list.length >= 2);
    if (list.length < 2) {
      return () => document.body.classList.remove("has-toc");
    }

    const update = () => {
      const offset = 150;
      let current = list[0].id;
      for (const item of list) {
        const el = document.getElementById(item.id);
        if (el && el.getBoundingClientRect().top <= offset) {
          current = item.id;
        }
      }
      setActive(current);
    };

    update();
    window.addEventListener("scroll", update, { passive: true });
    window.addEventListener("resize", update, { passive: true });
    return () => {
      document.body.classList.remove("has-toc");
      window.removeEventListener("scroll", update);
      window.removeEventListener("resize", update);
    };
  }, []);

  if (entries.length < 2) return null;

  return (
    <aside
      aria-label="On this page"
      className="pointer-events-none fixed inset-y-0 left-0 z-30 hidden w-56 bg-gradient-to-r from-ink via-ink/95 to-transparent pl-5 pr-6 pt-24 min-[1500px]:block 2xl:w-64"
    >
      <ol className="pointer-events-auto space-y-2.5 border-l border-edge pl-3 font-mono text-xs leading-snug">
        {entries.map((item, idx) => {
          const isCurrent = item.id === active;
          return (
            <li key={item.id}>
              <a
                href={`#${item.id}`}
                title={item.label}
                className={`group -ml-[13px] flex items-start gap-2 border-l-2 pl-3 transition ${
                  isCurrent
                    ? "border-jade font-semibold text-white"
                    : "border-transparent text-slate-300 hover:border-slate-500 hover:text-white"
                }`}
              >
                <span className={`shrink-0 tabular-nums ${isCurrent ? "text-jade" : "text-slate-400 group-hover:text-jade"}`}>
                  [{idx + 1}]
                </span>
                <span className="line-clamp-2">{item.label}</span>
              </a>
            </li>
          );
        })}
      </ol>
    </aside>
  );
}
