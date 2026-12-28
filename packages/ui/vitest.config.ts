import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [
    svelte({
      // Runes everywhere in workspace sources; dependencies keep their own mode.
      dynamicCompileOptions: ({ filename }) =>
        filename.replaceAll("\\", "/").includes("node_modules")
          ? { runes: false }
          : { runes: true },
    }),
  ],
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.ts"],
    setupFiles: ["./src/test-setup.ts"],
    passWithNoTests: false,
  },
  resolve: {
    conditions: ["browser"],
  },
});
