// End-to-end tests of the built interface against a real `veloce serve`.
// `bun run e2e`. Set PLAYWRIGHT_BROWSERS_PATH, or `bunx playwright install
// chromium-headless-shell` once.
import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "e2e",
  testMatch: "*.spec.ts",
  globalSetup: "./e2e/build.ts",
  // Each test has its own server; the machine is small.
  workers: 2,
  timeout: 60_000,
  expect: { timeout: 10_000 },
  reporter: "list",
  use: { locale: "en-US", trace: "retain-on-failure" },
});
