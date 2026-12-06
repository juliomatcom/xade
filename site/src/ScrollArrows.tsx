import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

// Where a section's top lands: just below the sticky header.
const OFFSET = 80;

function scrollDown() {
  const next = [...document.querySelectorAll("main > section, footer")].find((el) => el.getBoundingClientRect().top > OFFSET + 20);
  // With no section left (a footer taller than the screen), go to the end.
  if (next) window.scrollBy({ top: next.getBoundingClientRect().top - OFFSET });
  else window.scrollTo({ top: document.documentElement.scrollHeight });
}

function Arrow({ label, path, show, onClick }: { label: string; path: string; show: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onClick}
      className={`rounded-full border border-edge bg-slab/90 p-3 text-white shadow-lg backdrop-blur transition hover:border-jade hover:text-jade ${show ? "" : "invisible opacity-0"}`}
    >
      <svg viewBox="0 0 24 24" className="size-5" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d={path} />
      </svg>
    </button>
  );
}

/** Floating buttons: back to the top, and on to the next section. */
export default function ScrollArrows() {
  const { t } = useTranslation();
  const [show, setShow] = useState({ up: false, down: true });
  useEffect(() => {
    const update = () => {
      const up = window.scrollY > 200;
      const down = window.scrollY + window.innerHeight < document.documentElement.scrollHeight - 2;
      setShow((old) => (old.up === up && old.down === down ? old : { up, down }));
    };
    update();
    window.addEventListener("scroll", update, { passive: true });
    window.addEventListener("resize", update);
    return () => {
      window.removeEventListener("scroll", update);
      window.removeEventListener("resize", update);
    };
  }, []);

  return (
    <div className="fixed bottom-4 right-4 z-40 flex flex-col gap-2">
      <Arrow label={t("home.scroll.top")} path="M12 19V5m-7 7 7-7 7 7" show={show.up} onClick={() => window.scrollTo({ top: 0 })} />
      <Arrow label={t("home.scroll.down")} path="M12 5v14m7-7-7 7-7-7" show={show.down} onClick={scrollDown} />
    </div>
  );
}
