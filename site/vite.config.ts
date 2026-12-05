import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig(({ isSsrBuild }) => ({
  plugins: [react(), tailwindcss()],
  // One HTML entry per page; the SSR build takes its entry from the command line.
  build: isSsrBuild
    ? {}
    : {
        rollupOptions: {
          input: ["index.html", "t3-code-alternative/index.html", "shared-memory/index.html", "teams/index.html", "local-ai/index.html", "privacy/index.html", "terms/index.html"],
        },
      },
}));
