import { useEffect, useState } from "react";

type Entry = { id: string; label: string };

// Every section with a heading names itself in `data-toc`, in one or two words (`toc.*` strings).
function collectEntries(): Entry[] {
  const main = document.querySelector("main");
  if (!main) return [];
  const sections = Array.from(main.querySelectorAll<HTMLElement>(":scope > section"));
  const entries: Entry[] = [];
  sections.forEach((sec, idx) => {
    const heading = sec.querySelector<HTMLElement>("h1, h2");
    if (!heading) return;
    const prev = heading.previousElementSibling as HTMLElement | null;
    const eyebrow = prev?.classList.contains("uppercase") ? prev.textContent : null;
    const raw = (sec.dataset.toc ?? heading.dataset.toc ?? eyebrow ?? heading.textContent ?? "")
      .replace(/\s+/g, " ")
      .trim();
    if (!raw) return;
    let id = heading.id || sec.id;
    let target: HTMLElement = heading.id ? heading : sec;
    if (!id) {
      id = `section-${idx + 1}`;
      heading.id = id;
      target = heading;
    }
    target.classList.add("scroll-mt-28");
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
      const atBottom = window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 4;
      if (atBottom) {
        setActive(list[list.length - 1].id);
        return;
      }
      const offset = Math.min(200, Math.round(window.innerHeight * 0.28));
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
      className="pointer-events-auto fixed left-6 top-24 z-30 hidden w-44 min-[1500px]:block"
    >
      <ol className="space-y-2.5 font-sans text-sm leading-snug">
        {entries.map((item, idx) => {
          const isCurrent = item.id === active;
          return (
            <li key={item.id}>
              <a
                href={`#${item.id}`}
                title={item.label}
                onClick={() => setActive(item.id)}
                className={`group flex items-baseline gap-2 transition ${
                  isCurrent
                    ? "font-semibold text-white"
                    : "text-slate-300/85 hover:text-white"
                }`}
              >
                <span className={`shrink-0 font-mono text-xs tabular-nums ${isCurrent ? "text-jade" : "text-slate-400 group-hover:text-jade"}`}>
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
