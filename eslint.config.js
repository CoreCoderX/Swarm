import js from "@eslint/js";
import { defineConfig } from "eslint/config";
import svelte from "eslint-plugin-svelte";
import globals from "globals";
import ts from "typescript-eslint";

// --- Local rules -----------------------------------------------------------

const NAMED_COLORS =
  "white|black|red|green|blue|yellow|orange|purple|pink|gray|grey|brown|cyan|magenta|navy|teal|lime|maroon|olive|silver|aqua|fuchsia";
const COLOR_FUNCTION = String.raw`(?<![\w-])(?:rgba?|hsla?|hwb|oklch|oklab|lab|lch)\s*\(`;
const HEX_COLOR = String.raw`#[0-9a-fA-F]{3,8}\b`;
const COLOR_DECLARATION = String.raw`(?:^|[;{\s])(?:color|background|background-color|border-color|border-[a-z-]+-color|outline-color|fill|stroke|box-shadow|text-shadow)\s*:\s*([^;}"'\n]+)`;
const RADIUS_DECLARATION = String.raw`border(?:-[a-z]+)*-radius\s*:\s*([^;}\n]+)`;

function isTokenExempt(filename) {
  const normalized = filename.replaceAll("\\", "/");
  return (
    /\/packages\/ui\/src\/lib\/tokens\/tokens\.css$/.test(normalized) ||
    /\/packages\/ui\/scripts\/generate-tokens\.mjs$/.test(normalized) ||
    /\.test\.ts$/.test(normalized) ||
    /\/e2e\//.test(normalized) ||
    /\/playwright\.config\.ts$/.test(normalized) ||
    // Historical Phase 0 feasibility spikes are not shipped code.
    /\/spikes\//.test(normalized)
  );
}

function findMatches(text, regex) {
  const flags = regex.flags.includes("g") ? regex.flags : `${regex.flags}g`;
  const matcher = new RegExp(regex.source, flags);
  const matches = [];
  let match = matcher.exec(text);
  while (match !== null) {
    matches.push({
      index: match.index,
      value: match[0],
      length: match[0].length,
      groups: match.slice(1),
    });
    match = matcher.exec(text);
  }
  return matches;
}

/** Rejects hard-coded colors and corner radii outside design token files. */
const noHardcodedDesignValues = {
  meta: {
    type: "problem",
    docs: {
      description:
        "Disallow hard-coded colors and border radii outside @swarm/ui token definitions (AGENTS.md §10.2).",
    },
    schema: [],
    messages: {
      color:
        "Hard-coded color '{{value}}' is not allowed; use a --md-sys-color-* token (AGENTS.md §10.2).",
      radius:
        "Hard-coded border radius '{{value}}' is not allowed; use a --md-sys-shape-corner-* token (AGENTS.md §10.2).",
    },
  },
  create(context) {
    const filename = context.filename.replaceAll("\\", "/");
    if (isTokenExempt(filename)) {
      return {};
    }
    return {
      Program() {
        const sourceCode = context.sourceCode;
        const text = sourceCode.getText();

        const reportAt = (index, length, messageId, value) => {
          context.report({
            loc: {
              start: sourceCode.getLocFromIndex(index),
              end: sourceCode.getLocFromIndex(index + length),
            },
            messageId,
            data: { value: value.trim().slice(0, 60) },
          });
        };

        for (const match of findMatches(text, new RegExp(COLOR_FUNCTION, "gi"))) {
          reportAt(match.index, match.length, "color", match.value);
        }

        for (const match of findMatches(text, new RegExp(HEX_COLOR, "g"))) {
          const lineStart = text.lastIndexOf("\n", match.index) + 1;
          const before = text.slice(lineStart, match.index);
          // Skip fragment links and SVG/CSS id references such as href="#fade".
          if (
            /(?:href|id|for|aria-controls|aria-labelledby|aria-describedby)=["']?$/.test(before)
          ) {
            continue;
          }
          if (/url\($/.test(before)) {
            continue;
          }
          reportAt(match.index, match.length, "color", match.value);
        }

        const namedColor = new RegExp(String.raw`\b(?:${NAMED_COLORS})\b`, "i");
        for (const match of findMatches(text, new RegExp(COLOR_DECLARATION, "gi"))) {
          const value = match.groups[0] ?? "";
          if (namedColor.test(value)) {
            reportAt(match.index, match.length, "color", value);
          }
        }

        for (const match of findMatches(text, new RegExp(RADIUS_DECLARATION, "gi"))) {
          const value = (match.groups[0] ?? "").trim();
          const withoutVars = value.replace(/var\([^()]*(?:\([^()]*\)[^()]*)*\)/g, "").trim();
          if (withoutVars === "" || /^(?:0(?:px)?|inherit|initial|unset)$/.test(withoutVars)) {
            continue;
          }
          reportAt(match.index, match.length, "radius", value);
        }
      },
    };
  },
};

// --- Config ----------------------------------------------------------------

export default defineConfig(
  {
    ignores: [
      "**/node_modules/**",
      "**/dist/**",
      "**/build/**",
      "**/.svelte-kit/**",
      "**/coverage/**",
      "**/target/**",
      // Vendored librqbit crates (Rust patches) include upstream web UI assets
      // that are not part of this project's lint surface.
      "vendor/**",
      "**/gen/**",
      "**/playwright-report/**",
      "**/test-results/**",
      "**/src-tauri/gen/**",
      // Generated by Tauri Specta (`just bindings`); verified by
      // `just bindings-check`, not hand-edited to satisfy lint rules.
      "**/src/lib/ipc/bindings.ts",
      // Generated by `pnpm --filter @swarm/ui tokens`; verified by tokens:check.
      "**/packages/ui/src/lib/**/*.generated.ts",
      "**/packages/ui/src/lib/tokens/tokens.css",
    ],
  },
  js.configs.recommended,
  ...ts.configs.recommended,
  ...svelte.configs.recommended,
  {
    languageOptions: {
      globals: {
        ...globals.browser,
        ...globals.node,
      },
    },
  },
  {
    files: ["**/*.svelte", "**/*.svelte.ts", "**/*.svelte.js"],
    languageOptions: {
      parserOptions: {
        extraFileExtensions: [".svelte"],
        parser: ts.parser,
      },
    },
  },
  {
    plugins: {
      swarm: {
        rules: {
          "no-hardcoded-design-values": noHardcodedDesignValues,
        },
      },
    },
    rules: {
      // AGENTS.md §4: TypeScript strictness beyond the compiler.
      "@typescript-eslint/no-explicit-any": "error",
      "@typescript-eslint/no-non-null-assertion": "error",
      "@typescript-eslint/consistent-type-imports": "error",
      "@typescript-eslint/ban-ts-comment": [
        "error",
        {
          "ts-ignore": true,
          "ts-nocheck": true,
          "ts-expect-error": "allow-with-description",
        },
      ],
      eqeqeq: ["error", "always"],
      "no-console": "error",
      "no-eval": "error",
      "no-implied-eval": "error",
      "no-var": "error",
      "prefer-const": "error",
      // AGENTS.md §10.2: zero hard-coded colors/radii outside tokens.
      "swarm/no-hardcoded-design-values": "error",
    },
  },
  {
    // AGENTS.md §2.5 / §4: only apps/app/ui/src/lib/ipc may import Tauri APIs.
    files: ["apps/app/ui/src/**/*.{ts,js,svelte}", "packages/ui/src/**/*.{ts,js,svelte}"],
    ignores: ["apps/app/ui/src/lib/ipc/**"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          patterns: [
            {
              group: ["@tauri-apps/*"],
              message:
                "Only apps/app/ui/src/lib/ipc/** may import Tauri APIs (AGENTS.md §2.5, §4).",
            },
          ],
        },
      ],
    },
  },
  {
    files: ["**/*.config.{js,ts}", "**/vite.config.{js,ts}", "**/vitest.config.{js,ts}"],
    languageOptions: {
      globals: {
        ...globals.node,
      },
    },
  },
  ...svelte.configs.prettier,
);
