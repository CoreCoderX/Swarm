import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [
    sveltekit({
      compilerOptions: {
        // Svelte 5 runes everywhere in app code (AGENT.md §4); dependencies keep their own mode.
        runes: ({ filename }) =>
          filename.split(/[/\\]/).includes("node_modules") ? undefined : true,
      },
      // Tauri serves the client-rendered SPA from embedded files and loads index.html;
      // the fallback page handles any non-file route (TASK.md D7: adapter-static, SSR off).
      adapter: adapter({ fallback: "index.html", precompress: false, strict: true }),
    }),
  ],
  server: {
    port: 1420,
    strictPort: true,
  },
  clearScreen: false,
});
