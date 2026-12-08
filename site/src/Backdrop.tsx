import { clis } from "./Clis";

const glows = [
  ["-top-72 left-1/2 h-[52rem] w-[80rem] -translate-x-1/2", "rgb(16 185 129 / 0.22)"],
  ["-left-80 top-[28rem] size-[52rem]", "rgb(6 182 212 / 0.16)"],
  ["-right-80 top-[64rem] size-[54rem]", "rgb(139 92 246 / 0.17)"],
  ["-left-72 top-[118rem] size-[50rem]", "rgb(16 185 129 / 0.15)"],
  ["-right-72 top-[164rem] size-[44rem]", "rgb(245 158 11 / 0.1)"],
];

// Provider marks centred in cells of the 44px grid (see .fx-grid): a seeded layout, same on server and client.
const CELL = 44;
const SIZE = 28;
const marks = (() => {
  let seed = 11;
  const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
  const icons = Object.values(clis);
  const out: { icon: string; x: number; y: number; opacity: number }[] = [];
  for (let row = 0; row < 25; row++) {
    for (let col = 0; col < 120; col++) {
      if (rnd() > 0.1) continue;
      const y = row * CELL;
      out.push({ icon: icons[Math.floor(rnd() * icons.length)].icon, x: col * CELL, y, opacity: 0.22 * (1 - y / 1100) });
    }
  }
  return out;
})();

/** Page-wide colour glows and a faint grid, behind all content. */
export default function Backdrop() {
  return (
    <div aria-hidden="true" className="fx-backdrop pointer-events-none absolute inset-0 overflow-hidden">
      <div className="fx-grid absolute inset-x-0 top-0 h-[1100px]" />
      <div className="fx-marks absolute inset-x-0 top-0 h-[1100px]">
        {marks.map((m, n) => (
          <img key={n} src={m.icon} alt="" width={SIZE} height={SIZE} className="absolute grayscale" style={{ left: m.x + (CELL - SIZE) / 2, top: m.y + (CELL - SIZE) / 2, opacity: m.opacity }} />
        ))}
      </div>
      {glows.map(([place, color]) => (
        <div key={place} className={`absolute rounded-full ${place}`} style={{ background: `radial-gradient(closest-side, ${color}, transparent)` }} />
      ))}
    </div>
  );
}
