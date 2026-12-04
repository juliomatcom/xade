import { useEffect, useRef } from "react";
import * as THREE from "three";
import { clis } from "./Clis";

const SOURCES = Object.keys(clis).length;
const FPS = 30;

const vertex = `void main() { gl_Position = vec4(position.xy, 0.0, 1.0); }`;

// Everything is measured in CSS pixels with y down, like the DOM boxes it follows.
const fragment = `
uniform float uTime;
uniform vec2 uSize;
uniform float uScale;
uniform vec4 uSources[${SOURCES}]; // centre and half size of each pill

float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  vec2 u = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + 1.0), u.x), u.y);
}
float fbm(vec2 p) {
  float v = 0.0, a = 0.5;
  for (int i = 0; i < 4; i++) { v += a * noise(p); p = p * 2.03 + 17.0; a *= 0.5; }
  return v;
}

void main() {
  vec2 p = vec2(gl_FragCoord.x, uSize.y * uScale - gl_FragCoord.y) / uScale;
  float t = uTime;
  // Slow swirl bends the flames; fast noise rushing up frays their edges.
  float swirl = fbm(vec2(p.x * 0.035, p.y * 0.045 + t * 2.1)) - 0.47;
  float fray = fbm(vec2(p.x * 0.12, p.y * 0.065 + t * 4.4));

  float flame = 0.0, core = 0.0, heat = 0.0, near = 0.0, ceiling = 1e5;
  for (int i = 0; i < ${SOURCES}; i++) {
    vec2 c = uSources[i].xy, half_ = uSources[i].zw;
    ceiling = min(ceiling, c.y - half_.y);
    vec2 d = vec2(max(abs(p.x - c.x) - (half_.x - half_.y), 0.0), p.y - c.y);
    float rim = length(d) - half_.y; // distance to the pill itself

    // The fire is rooted at the pill's middle line, so it comes out from behind it.
    float up = c.y - p.y;
    float x = p.x + swirl * 30.0 * clamp(up / 34.0, 0.0, 1.0);
    // Each column has its own height, which makes separate pointed tongues.
    float tongue = smoothstep(0.28, 0.72, fbm(vec2(x * 0.075 + float(i) * 11.0, t * 1.5)));
    float height = half_.y + 7.0 + 16.0 * tongue;
    float f = 1.0 - up / height; // 1 at the root, 0 at the tip
    float sides = 1.0 - smoothstep(half_.x - 14.0, half_.x + 5.0, abs(x - c.x));
    float body = smoothstep(0.0, 0.42, f + (fray - 0.5) * 0.85) * sides * smoothstep(-3.0, 4.0, up);
    body *= mix(0.25, 1.0, smoothstep(-8.0, 0.0, rim)); // dim inside, so the name stays readable

    flame = max(flame, body);
    heat = max(heat, body * clamp(f, 0.0, 1.0));
    core = max(core, body * smoothstep(0.18, 0.56, f) * smoothstep(0.3, 0.62, fray));
    // Embers glowing along the lower edge.
    flame = max(flame, (1.0 - smoothstep(0.0, 6.0, rim)) * smoothstep(-1.0, 1.0, rim) * (0.25 + 0.5 * fray));
    near = max(near, 1.0 - smoothstep(0.0, 22.0, rim));
  }

  // Sparks drifting up from the fire.
  vec2 lane = vec2(p.x + swirl * 18.0, p.y + t * 34.0);
  vec2 cell = floor(lane / 14.0);
  float spark = step(0.93, hash(cell)) * (1.0 - smoothstep(0.6, 1.8, length(lane - (cell + 0.5) * 14.0)));
  spark *= near * (0.5 + 0.5 * sin(t * 9.0 + hash(cell + 7.0) * 6.3));

  // Nothing climbs into the buttons above, or shows a canvas border.
  float fade = smoothstep(ceiling - 24.0, ceiling - 14.0, p.y) * smoothstep(0.0, 14.0, uSize.y - p.y);
  vec3 color = mix(vec3(0.01, 0.36, 0.25), vec3(0.063, 0.725, 0.506), smoothstep(0.08, 0.45, heat));
  color = mix(color, vec3(0.43, 0.97, 0.62), smoothstep(0.1, 0.55, core));
  color = mix(color, vec3(0.93, 1.0, 0.8), smoothstep(0.5, 0.92, core));
  color = mix(color, vec3(0.8, 1.0, 0.85), spark);
  float alpha = clamp(flame * mix(0.7, 1.0, heat) + spark, 0.0, 1.0) * fade;
  gl_FragColor = vec4(color * alpha, alpha);
}
`;

/** Green fire behind its parent's content, burning around the pills marked `data-fire`. */
export default function CliFire() {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const el = host.current!;
    const parent = el.parentElement!;
    let renderer: THREE.WebGLRenderer;
    try {
      renderer = new THREE.WebGLRenderer({ alpha: true, antialias: false, powerPreference: "low-power" });
    } catch {
      return; // No WebGL: the page is complete without the fire.
    }
    el.appendChild(renderer.domElement);

    const uniforms = {
      uTime: { value: 8 },
      uSize: { value: new THREE.Vector2(1, 1) },
      uScale: { value: 1 },
      uSources: { value: Array.from({ length: SOURCES }, () => new THREE.Vector4()) },
    };
    const geometry = new THREE.PlaneGeometry(2, 2);
    // The shader writes premultiplied colour straight to the transparent canvas.
    const material = new THREE.ShaderMaterial({ uniforms, vertexShader: vertex, fragmentShader: fragment, blending: THREE.NoBlending });
    const scene = new THREE.Scene().add(new THREE.Mesh(geometry, material));
    const camera = new THREE.Camera();
    const draw = () => renderer.render(scene, camera);

    const measure = () => {
      const box = el.getBoundingClientRect();
      // Flames are soft, so a bit under the screen's resolution is plenty.
      const scale = Math.min(devicePixelRatio, 2) * 0.75;
      renderer.setPixelRatio(scale);
      renderer.setSize(box.width, box.height, false);
      uniforms.uScale.value = renderer.domElement.height / Math.max(box.height, 1);
      uniforms.uSize.value.set(box.width, box.height);
      const sources = parent.querySelectorAll("[data-fire]");
      uniforms.uSources.value.forEach((pill, n) => {
        const r = sources[Math.min(n, sources.length - 1)]?.getBoundingClientRect();
        if (r) pill.set(r.left + r.width / 2 - box.left, r.top + r.height / 2 - box.top, r.width / 2, r.height / 2);
      });
      draw();
    };
    const resized = new ResizeObserver(measure);
    resized.observe(el);
    resized.observe(parent);
    document.fonts?.ready.then(measure);

    // Animate only while on screen, and never for people who asked for less motion.
    const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
    let raf = 0;
    let last = 0;
    const tick = (now: number) => {
      raf = requestAnimationFrame(tick);
      if (now - last < 1000 / FPS) return;
      uniforms.uTime.value += last ? Math.min((now - last) / 1000, 0.1) : 0;
      last = now;
      draw();
    };
    const visible = new IntersectionObserver(([entry]) => {
      cancelAnimationFrame(raf);
      last = 0;
      if (entry.isIntersecting && !still) raf = requestAnimationFrame(tick);
    });
    visible.observe(el);

    return () => {
      cancelAnimationFrame(raf);
      resized.disconnect();
      visible.disconnect();
      geometry.dispose();
      material.dispose();
      renderer.dispose();
      renderer.domElement.remove();
    };
  }, []);

  return <div ref={host} aria-hidden="true" className="pointer-events-none absolute inset-x-0 -bottom-8 top-0 -z-10 transition-opacity duration-1000 starting:opacity-0 [&>canvas]:size-full" />;
}
