import { StrictMode, type ReactNode } from "react";
import { createRoot, hydrateRoot } from "react-dom/client";
import { I18nextProvider } from "react-i18next";
import { createI18n, localeFromPath, stripLocale } from ".";

// Renders `app` into #root in the URL's locale. The build prerenders the page there, so it is
// hydrated; in `vite dev` #root is empty and it is rendered.
export async function mount(app: ReactNode): Promise<void> {
  const i18n = await createI18n(localeFromPath(location.pathname), stripLocale(location.pathname));
  const root = document.getElementById("root")!;
  const tree = (
    <StrictMode>
      <I18nextProvider i18n={i18n}>{app}</I18nextProvider>
    </StrictMode>
  );
  if (root.hasChildNodes()) hydrateRoot(root, tree);
  else createRoot(root).render(tree);
}
