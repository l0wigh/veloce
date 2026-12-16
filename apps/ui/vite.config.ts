import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vitest/config";

// `bun run dev` talks to `veloce serve --listen 127.0.0.1:7879`. The server
// checks Host and Origin, so the proxy presents its own.
const server = "http://127.0.0.1:7879";
const through = { target: server, changeOrigin: true, headers: { origin: server } };

export default defineConfig({
  plugins: [svelte()],
  build: { target: "es2022", assetsInlineLimit: 0 },
  server: { proxy: { "/api": through, "/health": through, "/ws": { ...through, ws: true, rewriteWsOrigin: true } } },
  test: { include: ["src/**/*.test.ts"], passWithNoTests: true },
});
