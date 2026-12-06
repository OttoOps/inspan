import { readFileSync } from "node:fs";
import type { Server } from "node:http";
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import type { Connect, Plugin } from "vite";
import { defineConfig } from "vitest/config";
import { E2E_REMOTE_HOST } from "./e2e/hosts.ts";
import { E2E_READY, serveVoiceSocket } from "./e2e/voiceSocket.ts";

const inspan = process.env.INSPAN_URL ?? "http://127.0.0.1:47731";

const APP_CSP =
  "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; " +
  "img-src 'self' data:; manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

const tokenSources: ReadonlyArray<readonly [string, RegExp]> = [
  ["/", /<meta name="inspan-csrf" content="([^"{}]+)">/],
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

function isForeignOrigin(origin: string | undefined, host: string | undefined): boolean {
  if (!origin) return false;
  try {
    return new URL(origin).host !== host;
  } catch {
    return true;
  }
}

const WORKLET = fileURLToPath(new URL("../src/pcm-worklet.js", import.meta.url));

function serveWorklet(): Plugin {
  const handle: Connect.NextHandleFunction = (req, res, next) => {
    if (req.url?.split("?")[0] !== "/pcm-worklet.js") return next();
    res.setHeader("Content-Type", "text/javascript; charset=utf-8");
    res.setHeader("Cache-Control", "no-store");
    res.end(readFileSync(WORKLET));
  };
  return {
    name: "inspan-pcm-worklet",
    configureServer: (server) => void server.middlewares.use(handle),
    configurePreviewServer: (server) => void server.middlewares.use(handle),
  };
}

function e2eVoiceSocket(): Plugin {
  return {
    name: "inspan-e2e-voice-socket",
    configurePreviewServer: (server) => {
      if (process.env.INSPAN_E2E_VOICE !== "1") return;
      serveVoiceSocket(server.httpServer as Server);
      server.middlewares.use(E2E_READY, (_req, res) => {
        res.statusCode = 204;
        res.end();
      });
    },
  };
}

const BOOT = fileURLToPath(new URL("./src/theme/boot.js", import.meta.url));

function bootScript(): Plugin {
  let ref = "";
  let base = "/";
  return {
    name: "inspan-boot-script",
    configResolved: (config) => void (base = config.base),
    buildStart() {
      if (this.meta.watchMode) return;
      ref = this.emitFile({ type: "asset", name: "boot.js", source: readFileSync(BOOT, "utf8") });
    },
    transformIndexHtml: {
      order: "post",
      handler(html, ctx) {
        const file = ctx.bundle ? Object.values(ctx.bundle).find((f) => f.type === "asset" && f.names.includes("boot.js"))?.fileName : undefined;
        const src = file ? `${base}${file}` : ref ? null : `${base}@fs${BOOT}`;
        return src ? [{ tag: "script", attrs: { src }, injectTo: "head" }] : html;
      },
    },
  };
}

function inspanCsrf(): Plugin {
  return {
    name: "inspan-csrf",
    apply: "serve",
    async transformIndexHtml(html) {
      const token = await fetchCsrf();
      if (!token) {
        console.warn(`inspan-csrf: no CSRF token from ${inspan}/; mutations will be refused. That inspan needs the board built in: run npm run build, then rebuild and restart it`);
        return html;
      }
      return html.replace("{{CSRF}}", token);
    },
  };
}

export default defineConfig({
  base: "/",
  plugins: [react(), bootScript(), inspanCsrf(), serveWorklet(), e2eVoiceSocket()],
  server: {
    cors: false,
    proxy: {
      "/api": {
        target: inspan,
        changeOrigin: true,
        bypass: (req) => (isForeignOrigin(req.headers.origin, req.headers.host) ? false : undefined),
        configure: (proxy) => {
          proxy.on("proxyReq", (req) => {
            req.removeHeader("origin");
          });
        },
      },
    },
  },
  preview: {
    allowedHosts: [E2E_REMOTE_HOST],
    proxy: {},
    headers: { "Content-Security-Policy": APP_CSP },
  },
  build: {
    outDir: "dist",
    assetsInlineLimit: 0,
    sourcemap: false,
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            { name: "react", test: /node_modules[\\/](react|react-dom|scheduler)[\\/]/, priority: 2 },
            { name: "dockview", test: /node_modules[\\/]dockview[^\\/]*[\\/].*\.m?js$/, priority: 1 },
          ],
        },
      },
    },
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
    setupFiles: ["src/test/setup.ts"],
    restoreMocks: true,
    maxWorkers: process.env.CI ? undefined : 2,
  },
});
