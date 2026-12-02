// Injects each server-rendered page into its dist/ HTML (static HTML for crawlers).
import { readFileSync, writeFileSync, rmSync } from "node:fs";

const { pages } = await import("../dist-server/entry-server.js");
const marker = '<div id="root"></div>';
for (const [name, render] of Object.entries(pages)) {
  const file = `dist/${name}`;
  const html = readFileSync(file, "utf8");
  if (!html.includes(marker)) throw new Error(`prerender: #root marker not found in ${file}`);
  writeFileSync(file, html.replace(marker, () => `<div id="root">${render()}</div>`));
  console.log(`prerendered ${file}`);
}

// Every built page must be listed in the static sitemap, so a new page cannot ship unindexed.
const sitemap = readFileSync("dist/sitemap.xml", "utf8");
const missing = Object.keys(pages)
  .map((name) => (name === "index.html" ? "/" : `/${name.replace(/index\.html$/, "")}`))
  .filter((path) => !sitemap.includes(`<loc>https://xade.pro${path}</loc>`));
if (missing.length) throw new Error(`sitemap.xml is missing: ${missing.join(", ")}`);
// Pages update at least weekly; keep the declared cadence in that band.
const freqs = new Set([...sitemap.matchAll(/<changefreq>([^<]+)<\/changefreq>/g)].map((m) => m[1]));
const invalidFreq = [...freqs].filter((freq) => freq !== "daily" && freq !== "weekly");
if (invalidFreq.length) throw new Error(`sitemap.xml changefreq must be daily or weekly: ${invalidFreq.join(", ")}`);

rmSync("dist-server", { recursive: true, force: true });
