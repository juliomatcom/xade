import { useEffect, useState, type ComponentType } from "react";

const IGNITE_MS = 1500;

// Decorative and heavy (three.js): it waits until the page has loaded and painted.
export default function LazyFire() {
  const [Fire, setFire] = useState<ComponentType | null>(null);
  useEffect(() => {
    let timer = 0;
    const wait = () => {
      timer = window.setTimeout(() => import("./CliFire").then((m) => setFire(() => m.default)), IGNITE_MS);
    };
    if (document.readyState === "complete") wait();
    else addEventListener("load", wait, { once: true });
    return () => {
      clearTimeout(timer);
      removeEventListener("load", wait);
    };
  }, []);
  return Fire ? <Fire /> : null;
}
