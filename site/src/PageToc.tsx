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
    if (list.length === 0) return;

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
      window.removeEventListener("scroll", update);
      window.removeEventListener("resize", update);
    };
  }, []);

  if (entries.length < 2) return null;

  return (
    <aside
      aria-label="On this page"
      className="pointer-events-auto fixed left-5 top-24 z-30 hidden w-36 min-[1480px]:block 2xl:w-44"
    >
      <ol className="space-y-2.5 font-mono text-sm">
        {entries.map((item, idx) => {
          const isCurrent = item.id === active;
          return (
            <li key={item.id}>
              <a
                href={`#${item.id}`}
                title={item.label}
                className={`group flex items-baseline gap-2 transition ${
                  isCurrent ? "text-white" : "text-slate-500 hover:text-slate-200"
                }`}
              >
                <span className={`shrink-0 tabular-nums ${isCurrent ? "text-jade" : "text-slate-600 group-hover:text-slate-400"}`}>
                  [{idx + 1}]
                </span>
                <span className="truncate">{item.label}</span>
              </a>
            </li>
          );
        })}
      </ol>
    </aside>
  );
}
