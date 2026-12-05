import { defineConfig, devices } from "@playwright/test";
import { E2E_READY } from "./e2e/voiceSocket.ts";

const port = Number(process.env.E2E_PORT ?? 4174);
const outDir = process.env.E2E_OUT ?? "dist";

export default defineConfig({
  testDir: "e2e",
  forbidOnly: !!process.env.CI,
  retries: 0,
  workers: process.env.CI ? undefined : 2,
  reporter: "list",
  use: {
    baseURL: `http://127.0.0.1:${port}/v2/`,
    trace: "retain-on-failure",
  },
  projects: [
    { name: "desktop", use: { ...devices["Desktop Chrome"] } },
    { name: "phone", use: { ...devices["Pixel 7"], viewport: { width: 390, height: 844 } } },
  ],
  webServer: {
    command: `npx vite build --outDir ${outDir} && npx vite preview --outDir ${outDir} --strictPort --port ${port} --host 127.0.0.1`,
    url: `http://127.0.0.1:${port}${E2E_READY}`,
    reuseExistingServer: !process.env.CI,
    env: { INSPAN_E2E_VOICE: "1" },
  },
});
