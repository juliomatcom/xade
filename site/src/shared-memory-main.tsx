import { StrictMode } from "react";
import { createRoot, hydrateRoot } from "react-dom/client";
import SharedMemory from "./SharedMemory";
import "./index.css";
import "./t3.css";

const root = document.getElementById("root")!;
const app = (
  <StrictMode>
    <SharedMemory />
  </StrictMode>
);

// The build prerenders the page into #root; hydrate it. In `vite dev` it is empty.
if (root.hasChildNodes()) hydrateRoot(root, app);
else createRoot(root).render(app);
