import react from "@vitejs/plugin-react";
import type { Plugin } from "vite";
import { defineConfig } from "vitest/config";

const inspan = process.env.INSPAN_URL ?? "http://127.0.0.1:47731";

const tokenSources: ReadonlyArray<readonly [string, RegExp]> = [
  ["/v2/", /<meta name="inspan-csrf" content="([^"{}]+)">/],
  ["/", /const CSRF = "([^"{}]+)";/],
];

async function fetchCsrf(): Promise<string | null> {
  for (const [path, pattern] of tokenSources) {
    try {
      const res = await fetch(new URL(path, inspan));
      const match = pattern.exec(await res.text());
      if (match?.[1]) return match[1];
    } catch {
      return null;
    }
  }
  return null;
}

function inspanCsrf(): Plugin {
  return {
    name: "inspan-csrf",
    apply: "serve",
    async transformIndexHtml(html) {
      const token = await fetchCsrf();
      if (!token) {
        console.warn(`inspan-csrf: no CSRF token from ${inspan}; mutations will be refused`);
        return html;
      }
      return html.replace("{{CSRF}}", token);
    },
  };
}

export default defineConfig({
  base: "/v2/",
  plugins: [react(), inspanCsrf()],
  server: {
    proxy: {
      "/api": {
        target: inspan,
        changeOrigin: true,
        ws: true,
        configure: (proxy) => {
          proxy.on("proxyReq", (req) => {
            req.removeHeader("origin");
          });
        },
      },
    },
  },
  preview: {
    proxy: {},
  },
  build: {
    outDir: "dist",
    assetsInlineLimit: 0,
    sourcemap: false,
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
    setupFiles: ["src/test/setup.ts"],
    restoreMocks: true,
  },
});
