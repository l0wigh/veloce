// End-to-end tests of the built interface against a real `veloce serve`.
// `bun run e2e`. Set PLAYWRIGHT_BROWSERS_PATH, or `bunx playwright install
// chromium-headless-shell` once.
import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "e2e",
  testMatch: "*.spec.ts",
  globalSetup: "./e2e/build.ts",
  // Each test has its own server and its own ports: they share nothing.
  fullyParallel: true,
  // Four on the six cores of the machine, which also runs the real service.
  workers: 4,
  timeout: 60_000,
  expect: { timeout: 10_000 },
  reporter: "list",
  use: {
    locale: "en-US",
    // Without the film of the page, which cost a third of the processor. The snapshots stay.
    trace: { mode: "retain-on-failure", screenshots: false, snapshots: true, sources: true },
  },
});
