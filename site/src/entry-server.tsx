import { renderToString } from "react-dom/server";
import App from "./App";
import T3Alternative from "./T3Alternative";

// Keyed by the HTML file in dist/ that each render is injected into.
export const pages = {
  "index.html": () => renderToString(<App />),
  "t3-code-alternative/index.html": () => renderToString(<T3Alternative />),
};
