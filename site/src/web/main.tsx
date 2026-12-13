// Entry of the /web/ phone page. Deliberately not i18n/mount.tsx: that redirects other locales
// to /es/web/ and friends, which do not exist.
import { createRoot } from "react-dom/client";
import App from "./App.tsx";

const root = document.getElementById("root");
if (root) createRoot(root).render(<App />);
