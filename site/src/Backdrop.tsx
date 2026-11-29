const glows = [
  ["-top-72 left-1/2 h-[52rem] w-[80rem] -translate-x-1/2", "rgb(16 185 129 / 0.22)"],
  ["-left-80 top-[28rem] size-[52rem]", "rgb(6 182 212 / 0.16)"],
  ["-right-80 top-[64rem] size-[54rem]", "rgb(139 92 246 / 0.17)"],
  ["-left-72 top-[118rem] size-[50rem]", "rgb(16 185 129 / 0.15)"],
  ["-right-72 top-[164rem] size-[44rem]", "rgb(245 158 11 / 0.1)"],
];

/** Page-wide colour glows and a faint grid, behind all content. */
export default function Backdrop() {
  return (
    <div aria-hidden="true" className="pointer-events-none absolute inset-0 overflow-hidden">
      <div className="fx-grid absolute inset-x-0 top-0 h-[1100px]" />
      {glows.map(([place, color]) => (
        <div key={place} className={`absolute rounded-full ${place}`} style={{ background: `radial-gradient(closest-side, ${color}, transparent)` }} />
      ))}
    </div>
  );
}
