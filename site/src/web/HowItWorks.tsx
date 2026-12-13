import type { CSSProperties } from "react";
import { useT } from "./useT.ts";

// A looping four-scene explainer: scan, match the code, allow, then drive your sessions.
// Pure SVG and CSS, so it stays sharp at any size and costs almost nothing.

const CAPTIONS = ["how1", "how2", "how3", "how4"] as const;

const N = 15;

/** A QR-looking code: three 7x7 finder patterns plus fixed data modules. */
function dark(r: number, k: number): boolean {
  const finder = (r0: number, k0: number) => {
    const [y, x] = [r - r0, k - k0];
    if (y < 0 || y > 7 || x < 0 || x > 7) return null; // includes the 1-module quiet border
    if (y === 7 || x === 7) return false;
    return y === 0 || y === 6 || x === 0 || x === 6 || (y >= 2 && y <= 4 && x >= 2 && x <= 4);
  };
  const f = finder(0, 0) ?? finder(0, N - 7) ?? finder(N - 7, 0);
  if (f !== null) return f;
  return (r * 5 + k * 3 + r * k) % 4 < 2;
}

function Qr({ x, y, size }: { x: number; y: number; size: number }) {
  const c = size / N;
  const cells = [];
  for (let r = 0; r < N; r++) {
    for (let k = 0; k < N; k++) {
      if (dark(r, k)) cells.push(<rect key={`${r}-${k}`} x={x + k * c} y={y + r * c} width={c} height={c} />);
    }
  }
  return <g fill="currentColor" shapeRendering="crispEdges">{cells}</g>;
}

export function HowItWorks() {
  const t = useT();
  const scene = (n: number): CSSProperties => ({ animationDelay: `${n * 3}s` });
  return (
    <figure className="how" aria-label={t("how_aria")}>
      <svg viewBox="0 0 320 140" role="img" aria-hidden="true">
        {/* computer */}
        <rect x="14" y="16" width="148" height="92" className="dev" />
        <path d="M4 114h168" className="dev" />
        {/* phone */}
        <rect x="236" y="22" width="54" height="104" rx="5" className="dev" />
        {/* the direct local-network link */}
        <path d="M162 62 C190 40 210 40 236 62" className="wire" />

        <g className="scene" style={scene(0)}>
          <g className="jade"><Qr x={57} y={31} size={62} /></g>
          <g className="bracket">
            <path d="M247 43v-7h7M272 36h7v7M279 105v7h-7M254 112h-7v-7" />
          </g>
          <rect x="250" y="46" width="26" height="2" className="scan" />
        </g>

        <g className="scene" style={scene(1)}>
          <text x="88" y="70" className="code" textAnchor="middle">4 2 7 1</text>
          <text x="263" y="70" className="code small" textAnchor="middle">4271</text>
          <path d="M162 62 C190 40 210 40 236 62" className="wire hot" />
        </g>

        <g className="scene" style={scene(2)}>
          <rect x="52" y="52" width="72" height="24" className="btn" />
          <text x="88" y="68" className="btn-label" textAnchor="middle">Allow</text>
          <text x="263" y="70" className="tiny" textAnchor="middle">Wait…</text>
          <path d="M162 62 C190 40 210 40 236 62" className="wire hot" />
        </g>

        <g className="scene" style={scene(3)}>
          <path d="M26 30h30M26 42h22M26 54h28" className="lines" />
          <path d="M70 34h80M70 46h64M70 58h72M70 70h50" className="lines faint" />
          {[40, 62, 84].map((y, i) => (
            <g key={y}>
              <circle cx="248" cy={y} r="3" className={i === 0 ? "d-run" : "d-idle"} />
              <path d={`M256 ${y}h26`} className="lines" />
            </g>
          ))}
          <path d="M162 62 C190 40 210 40 236 62" className="wire flow" />
        </g>
      </svg>
      <div className="how-caps" aria-live="off">
        {CAPTIONS.map((c, i) => (
          <figcaption key={c} className="scene cap" style={scene(i)}>
            <b>{i + 1}</b> {t(c)}
          </figcaption>
        ))}
      </div>
    </figure>
  );
}
