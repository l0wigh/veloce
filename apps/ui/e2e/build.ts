// The interface first, then the binary that embeds it.
import { execSync } from "node:child_process";
import { resolve } from "node:path";

export default function build() {
  const ui = resolve(import.meta.dirname, "..");
  execSync("bun run build", { cwd: ui, stdio: "inherit" });
  execSync("cargo build -p veloce", {
    cwd: resolve(ui, "../.."),
    stdio: "inherit",
    env: { CARGO_PROFILE_DEV_DEBUG: "0", CARGO_INCREMENTAL: "0", ...process.env },
  });
  // The MCP server of the tests of the Settings page.
  execSync("cargo build -p veloce-mcp --example mcp-test-server", {
    cwd: resolve(ui, "../.."),
    stdio: "inherit",
    env: { CARGO_PROFILE_DEV_DEBUG: "0", CARGO_INCREMENTAL: "0", ...process.env },
  });
}
