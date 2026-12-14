// The phone page and the desktop ship from the same version: a page built from 0.32.0 knows
// protocol and features of Xade Code 0.32.0. A mismatch is shown so the older side gets updated.

/// Which side is behind: the desktop (update Xade Code) or this page (reload it).
export type VersionGap = "match" | "update_desktop" | "reload_page";

/// Compares dotted numeric versions; a pre-release or build suffix is ignored.
export function compareVersions(a: string, b: string): number {
  const parts = (v: string) => v.split(/[-+]/)[0].split(".").map((n) => Number.parseInt(n, 10) || 0);
  const [x, y] = [parts(a), parts(b)];
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);
    if (d !== 0) return Math.sign(d);
  }
  return 0;
}

export function versionGap(page: string, desktop: string): VersionGap {
  const c = compareVersions(page, desktop);
  return c === 0 ? "match" : c > 0 ? "update_desktop" : "reload_page";
}
