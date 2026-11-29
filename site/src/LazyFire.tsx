import { useEffect, useState, type ComponentType } from "react";

// Decorative and client-only: load after first paint so it never delays content.
export default function LazyFire() {
  const [Fire, setFire] = useState<ComponentType | null>(null);
  useEffect(() => {
    import("./CliFire").then((m) => setFire(() => m.default));
  }, []);
  return Fire ? <Fire /> : null;
}
