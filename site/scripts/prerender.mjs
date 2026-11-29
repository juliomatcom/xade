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
rmSync("dist-server", { recursive: true, force: true });
