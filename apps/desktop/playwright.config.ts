import { defineConfig, devices } from "@playwright/test";

// UI tests run the app in a browser against the in-memory mock backend.
export default defineConfig({
  testDir: "./e2e",
  fullyParallel: true,
  reporter: [["list"]],
  use: {
    baseURL: "http://127.0.0.1:1430",
    viewport: { width: 360, height: 460 },
    deviceScaleFactor: 2,
    reducedMotion: "reduce",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"], viewport: { width: 360, height: 460 }, deviceScaleFactor: 2 } }],
  webServer: {
    command: "pnpm exec vite --port 1430 --strictPort --host 127.0.0.1",
    url: "http://127.0.0.1:1430",
    reuseExistingServer: true,
    timeout: 60_000,
  },
});
