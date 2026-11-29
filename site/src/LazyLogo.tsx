import { useEffect, useRef, useState, type ComponentType } from "react";

// three.js is client-only and heavy: load it only when the logo is about to scroll into view.
export default function LazyLogo() {
  const [Logo, setLogo] = useState<ComponentType | null>(null);
  const placeholder = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const near = new IntersectionObserver(
      ([entry]) => {
        if (!entry.isIntersecting) return;
        near.disconnect();
        import("./JadeLogo").then((m) => setLogo(() => m.default));
      },
      { rootMargin: "600px" },
    );
    near.observe(placeholder.current!);
    return () => near.disconnect();
  }, []);
  return Logo ? <Logo /> : <div ref={placeholder} className="size-full" role="img" aria-label="Xade jade logo" />;
}
