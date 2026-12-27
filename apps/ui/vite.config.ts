import { svelte } from "@sveltejs/vite-plugin-svelte";
import { createHash } from "node:crypto";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { brotliCompressSync } from "node:zlib";
import type { Plugin } from "vite";
import { defineConfig } from "vitest/config";

/** `src/pwa/sw.js`, with the list of the built files. */
function serviceWorker(): Plugin {
  return {
    name: "veloce-sw",
    apply: "build",
    generateBundle(_, bundle) {
      const icons = readdirSync("public/icons").map((f) => `/icons/${f}`);
      const built = Object.keys(bundle).map((f) => `/${f}`);
      if (!built.includes("/index.html")) built.push("/index.html");
      const files = [...built, ...icons, "/manifest.webmanifest"].sort();
      const hash = createHash("sha256").update(JSON.stringify(files));
      // Hashed names change with their content; these do not.
      hash.update(readFileSync("index.html"));
      for (const f of [...icons, "/manifest.webmanifest"]) hash.update(readFileSync(`public${f}`));
      const source = readFileSync("src/pwa/sw.js", "utf8")
        .replace("__VERSION__", hash.digest("hex").slice(0, 12))
        .replace("__PRECACHE__", JSON.stringify(files));
      this.emitFile({ type: "asset", fileName: "sw.js", source });
      // Notifications have a worker of their own, which caches nothing.
      const push = readFileSync("src/pwa/push-sw.js", "utf8");
      this.emitFile({ type: "asset", fileName: "push-sw.js", source: push });
    },
  };
}

/** A brotli copy of each script and style sheet, that the server sends as it is. */
function compressed(): Plugin {
  return {
    name: "veloce-brotli",
    apply: "build",
    writeBundle({ dir }, bundle) {
      for (const name of Object.keys(bundle).filter((f) => /^assets\/.*\.(js|css)$/.test(f))) {
        writeFileSync(`${dir}/${name}.br`, brotliCompressSync(readFileSync(`${dir}/${name}`)));
      }
    },
  };
}

// `bun run dev` talks to `veloce serve --listen 127.0.0.1:7879`. The server
// checks Host and Origin, so the proxy presents its own.
const server = "http://127.0.0.1:7879";
const through = { target: server, changeOrigin: true, headers: { origin: server } };

export default defineConfig({
  plugins: [svelte(), serviceWorker(), compressed()],
  // No inline script, for the Content-Security-Policy.
  build: { target: "es2022", assetsInlineLimit: 0, modulePreload: { polyfill: false } },
  server: { proxy: { "/api": through, "/health": through, "/ws": { ...through, ws: true, rewriteWsOrigin: true } } },
  // The tests mount components: the Svelte of the browser, not of a server.
  resolve: process.env.VITEST ? { conditions: ["browser"] } : undefined,
  test: { include: ["src/**/*.test.ts"] },
});
