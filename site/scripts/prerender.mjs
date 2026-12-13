// Injects each server-rendered page into its dist/ HTML (static HTML for crawlers), once per locale:
// English at dist/<page>, the others at dist/<prefix>/<page> with their <head> translated.
import { readFileSync, writeFileSync, mkdirSync, rmSync } from "node:fs";
import { dirname } from "node:path";

const ORIGIN = "https://xadecode.com";
const { pages, render, LOCALES, LOCALE_TAGS, localePath } = await import("../dist-server/entry-server.js");
const marker = '<div id="root"></div>';

const pathOf = (page) => (page === "index.html" ? "/" : `/${page.replace(/index\.html$/, "")}`);
const fileOf = (path) => `dist${path}index.html`;
const escape = (s) => s.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

// Replaces the one match of `re` in `html`, failing the build when the template lacks it.
function swap(html, re, value, file) {
  if (!re.test(html)) throw new Error(`prerender: ${re} not found in ${file}`);
  return html.replace(re, (_, before, after) => `${before}${value}${after}`);
}

function localizeJsonLd(html, locale, url, head) {
  const lang = LOCALE_TAGS[locale].lang;
  return html.replace(/(<script type="application\/ld\+json">)([\s\S]*?)(<\/script>)/g, (_, open, body, close) => {
    const data = JSON.parse(body);
    const nodes = Array.isArray(data["@graph"]) ? data["@graph"] : [data];
    for (const node of nodes) {
      if (typeof node.inLanguage === "string") node.inLanguage = lang;
      if (node["@type"] === "WebPage") {
        node["@id"] = `${url}#webpage`;
        node.url = url;
        node.name = head.title;
        if (typeof node.description === "string") node.description = head.description;
      } else if (node["@type"] === "WebSite") {
        if (typeof node.description === "string") node.description = head.description;
      }
    }
    return `${open}\n      ${JSON.stringify(data, null, 2).replace(/\n/g, "\n      ")}\n    ${close}`;
  });
}

function localize(template, file, locale, path, head) {
  const url = ORIGIN + localePath(path, locale);
  const meta = (attr, name, value) => [new RegExp(`(<meta ${attr}="${name}" content=")[^"]*(")`), escape(value)];
  let html = template;
  for (const [re, value] of [
    [/(<html lang=")[^"]*(")/, LOCALE_TAGS[locale].lang],
    [/(<title>)[^<]*(<\/title>)/, escape(head.title)],
    meta("name", "description", head.description),
    meta("property", "og:title", head.ogTitle),
    meta("property", "og:description", head.ogDescription),
    meta("name", "twitter:title", head.ogTitle),
    meta("name", "twitter:description", head.ogDescription),
    meta("property", "og:locale", LOCALE_TAGS[locale].og),
    meta("property", "og:url", url),
    [/(<link rel="canonical" href=")[^"]*(")/, url],
  ]) {
    html = swap(html, re, value, file);
  }
  const ogAlternates = LOCALES.filter((l) => l !== locale)
    .map((l) => `<meta property="og:locale:alternate" content="${LOCALE_TAGS[l].og}" />`)
    .join("\n    ");
  html = html.replace(/\s*<meta property="og:locale:alternate" content="[^"]*" \/>/g, "");
  html = html.replace(/(<meta property="og:locale" content="[^"]*" \/>)/, `$1\n    ${ogAlternates}`);
  // Every locale lists all of them, plus English as the default.
  const alternates = [...LOCALES.map((l) => [LOCALE_TAGS[l].hreflang, l]), ["x-default", "en"]]
    .map(([tag, l]) => `<link rel="alternate" hreflang="${tag}" href="${ORIGIN}${localePath(path, l)}" />`)
    .join("\n    ");
  html = html.replace(/\s*<link rel="alternate" hreflang="[^"]*" href="[^"]*" \/>/g, "");
  html = html.replace(/(<link rel="canonical" href="[^"]*" \/>)/, `$1\n    ${alternates}`);
  return localizeJsonLd(html, locale, url, head);
}

const urls = [];
// Pages that opt out of indexing are not listed in the sitemap.
const noindexPages = new Set();
for (const page of pages) {
  const template = readFileSync(`dist/${page}`, "utf8");
  if (!template.includes(marker)) throw new Error(`prerender: #root marker not found in dist/${page}`);
  const path = pathOf(page);
  if (/<meta name="robots" content="noindex/.test(template)) noindexPages.add(page);
  // One at a time: each render sets the active locale its links read.
  for (const locale of LOCALES) {
    const { html: body, head } = await render(page, locale);
    const file = fileOf(localePath(path, locale));
    const html = localize(template, file, locale, path, head).replace(marker, () => `<div id="root">${body}</div>`);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, html);
    if (!noindexPages.has(page)) urls.push(localePath(path, locale));
    console.log(`prerendered ${file}`);
  }
}

// Every built page, in every locale, must be listed in the static sitemap with hreflang alternates.
const sitemap = readFileSync("dist/sitemap.xml", "utf8");
if (!sitemap.includes('xmlns:xhtml="http://www.w3.org/1999/xhtml"')) {
  throw new Error("sitemap.xml is missing xmlns:xhtml namespace for hreflang alternates");
}
const missing = urls.filter((path) => !sitemap.includes(`<loc>${ORIGIN}${path}</loc>`));
if (missing.length) throw new Error(`sitemap.xml is missing: ${missing.join(", ")}`);
for (const page of pages) {
  if (noindexPages.has(page)) continue;
  const path = pathOf(page);
  for (const [tag, l] of [...LOCALES.map((l) => [LOCALE_TAGS[l].hreflang, l]), ["x-default", "en"]]) {
    const link = `<xhtml:link rel="alternate" hreflang="${tag}" href="${ORIGIN}${localePath(path, l)}"/>`;
    if (!sitemap.includes(link)) throw new Error(`sitemap.xml is missing alternate: ${link}`);
  }
}
// Pages update at least weekly; keep the declared cadence in that band.
const freqs = new Set([...sitemap.matchAll(/<changefreq>([^<]+)<\/changefreq>/g)].map((m) => m[1]));
const invalidFreq = [...freqs].filter((freq) => freq !== "daily" && freq !== "weekly");
if (invalidFreq.length) throw new Error(`sitemap.xml changefreq must be daily or weekly: ${invalidFreq.join(", ")}`);

rmSync("dist-server", { recursive: true, force: true });
