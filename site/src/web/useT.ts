// The phone page speaks through the site's own i18n (copy in `locales/*.json` under `web`), so it
// is prerendered and localized like every other page: `/remote/`, `/es/remote/`, `/pl/remote/`, `/zh-tw/remote/`.
import { createElement } from "react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { Messages } from "../i18n";

export type WebKey = keyof Messages["web"];
export type T = (key: WebKey, vars?: Record<string, string | number>) => string;

export function useT(): T {
  const { t } = useTranslation();
  return (key, vars) => String(t(`web.${key}` as never, vars as never) as unknown);
}

/** Text with `**bold**` parts as React elements. */
export function rich(text: string): ReactNode[] {
  return text.split("**").map((part, i) => (i % 2 ? createElement("b", { key: i }, part) : part));
}
