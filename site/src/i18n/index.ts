// The site's languages: English at `/`, the others under a path prefix (`/es/teams/`). The locale
// comes from the URL alone, so the prerendered HTML and the client hydrate in the same language.
// Copy lives in `locales/<lang>.json`; keys are typed from `en.json`, and a missing key falls back
// to English.
import i18next, { type i18n } from "i18next";
import { initReactI18next } from "react-i18next";
import en from "./locales/en.json";

export const LOCALES = ["en", "es", "pl", "zh-TW"] as const;
export type Locale = (typeof LOCALES)[number];

// The URL prefix of each locale; English has none.
const PREFIX: Record<Locale, string> = { en: "", es: "/es", pl: "/pl", "zh-TW": "/zh-tw" };

// Short code for the navbar trigger, and full native name for the dropdown menu items.
export const LOCALE_LABEL: Record<Locale, string> = { en: "EN", es: "ES", pl: "PL", "zh-TW": "繁體中文" };
export const LOCALE_NAME: Record<Locale, string> = { en: "English", es: "Español", pl: "Polski", "zh-TW": "繁體中文" };

// `<html lang>`, `hreflang` and `og:locale` for each locale.
export const LOCALE_TAGS: Record<Locale, { lang: string; hreflang: string; og: string }> = {
  en: { lang: "en", hreflang: "en", og: "en_US" },
  es: { lang: "es", hreflang: "es", og: "es_ES" },
  pl: { lang: "pl", hreflang: "pl", og: "pl_PL" },
  "zh-TW": { lang: "zh-Hant-TW", hreflang: "zh-Hant", og: "zh_TW" },
};

export type Messages = typeof en;

declare module "i18next" {
  interface CustomTypeOptions {
    defaultNS: "translation";
    resources: { translation: Messages };
  }
}

// Only the active locale is fetched; English is always bundled as the fallback.
const loaders = import.meta.glob<{ default: Partial<Messages> }>(["./locales/*.json", "!./locales/en.json"]);

// The locale a pathname is in (`/pl/teams/` → `pl`); anything unprefixed is English.
export function localeFromPath(pathname: string): Locale {
  const first = pathname.split("/")[1]?.toLowerCase();
  return LOCALES.find((l) => l !== "en" && PREFIX[l].slice(1) === first) ?? "en";
}

// `pathname` without its locale prefix (`/pl/teams/` → `/teams/`).
export function stripLocale(pathname: string): string {
  const prefix = PREFIX[localeFromPath(pathname)];
  return pathname.slice(prefix.length) || "/";
}

// A site path (`/`, `/teams/`, `/#install`) in `lang`.
export function localePath(path: string, lang: Locale): string {
  return PREFIX[lang] + path;
}

// The locale being rendered: set before each server render and once on the client, so links need
// no hook and both sides produce the same HTML.
let active: Locale = "en";
// The page being rendered, without its locale prefix (`/teams/`).
let activePage = "/";

const LANG_STORAGE_KEY = "xade:lang";

// Persist the user's explicit language choice so unprefixed visits redirect to it.
export function saveLocale(lang: Locale): void {
  try {
    localStorage.setItem(LANG_STORAGE_KEY, lang);
  } catch {
    // Ignore storage quota / privacy mode errors.
  }
}

export function savedLocale(): Locale | null {
  try {
    const v = localStorage.getItem(LANG_STORAGE_KEY);
    return LOCALES.find((l) => l === v) ?? null;
  } catch {
    return null;
  }
}

// The locale being rendered.
export function activeLocale(): Locale {
  return active;
}

// The page being rendered in `lang`: where the language switcher links.
export function pageIn(lang: Locale): string {
  return localePath(activePage, lang);
}

// A site path in the locale being rendered: use for every internal link.
export function href(path: string): string {
  return localePath(path, active);
}

// An i18next instance in `locale`, ready to render `page` (`/teams/`); also makes both active.
export async function createI18n(locale: Locale, page: string): Promise<i18n> {
  const resources: Record<string, { translation: Partial<Messages> }> = { en: { translation: en } };
  if (locale !== "en") {
    const load = loaders[`./locales/${locale}.json`];
    if (load) resources[locale] = { translation: (await load()).default };
  }
  const instance = i18next.createInstance();
  await instance.use(initReactI18next).init({
    lng: locale,
    fallbackLng: "en",
    resources,
    initAsync: false,
    interpolation: { escapeValue: false },
  });
  active = locale;
  activePage = page;
  return instance;
}
