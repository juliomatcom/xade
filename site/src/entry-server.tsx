import { renderToString } from "react-dom/server";
import App from "./App";
import Privacy from "./Privacy";
import SharedMemory from "./SharedMemory";
import T3Alternative from "./T3Alternative";
import LocalAI from "./LocalAI";
import Teams from "./Teams";
import Terms from "./Terms";

// Keyed by the HTML file in dist/ that each render is injected into.
export const pages = {
  "index.html": () => renderToString(<App />),
  "t3-code-alternative/index.html": () => renderToString(<T3Alternative />),
  "shared-memory/index.html": () => renderToString(<SharedMemory />),
  "teams/index.html": () => renderToString(<Teams />),
  "local-ai/index.html": () => renderToString(<LocalAI />),
  "privacy/index.html": () => renderToString(<Privacy />),
  "terms/index.html": () => renderToString(<Terms />),
};
