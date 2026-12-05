import { StrictMode } from "react";
import { createRoot, hydrateRoot } from "react-dom/client";
import App from "./App";
import "./index.css";

const root = document.getElementById("root")!;
const app = (
  <StrictMode>
    <App />
  </StrictMode>
);

// The build prerenders the page into #root; hydrate it. In `vite dev` it is empty.
if (root.hasChildNodes()) hydrateRoot(root, app);
else createRoot(root).render(app);

// Arriving from another page with a hash (`/#why`): the browser's own anchor scroll runs before
// the client-rendered section exists (always in `vite dev`), and late layout shifts move it
// afterwards. Scroll again once rendered, a few times, until the user scrolls on their own.
function scrollToHash() {
  const id = decodeURIComponent(location.hash.slice(1));
  if (!id) return;
  let userScrolled = false;
  const stop = () => {
    userScrolled = true;
  };
  addEventListener("wheel", stop, { once: true, passive: true });
  addEventListener("touchmove", stop, { once: true, passive: true });
  addEventListener("keydown", stop, { once: true });
  for (const delay of [0, 150, 500, 1200]) {
    setTimeout(() => {
      if (userScrolled) return;
      document.getElementById(id)?.scrollIntoView({ behavior: "instant", block: "start" });
    }, delay);
  }
}
scrollToHash();
