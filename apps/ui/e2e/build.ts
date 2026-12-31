// The interface first, then the binary that embeds it. With `E2E_NO_BUILD=1`,
// what `E2E_TARGET` already holds is tested: whoever sets it has just built it.
import { execSync } from "node:child_process";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { BINARY, MCP_SERVER, TARGET } from "./veloce";

export default function build() {
  if (process.env.E2E_NO_BUILD === "1") {
    const missing = [BINARY, MCP_SERVER].filter((path) => !existsSync(path));
    if (missing.length) throw new Error(`E2E_NO_BUILD=1, but not built: ${missing.join(", ")}`);
    return;
  }
  const ui = resolve(import.meta.dirname, "..");
  const cwd = resolve(ui, "../..");
  // Where the tests look for it.
  const env = {
    CARGO_PROFILE_DEV_DEBUG: "0",
    CARGO_INCREMENTAL: "0",
    ...process.env,
    CARGO_TARGET_DIR: TARGET,
  };
  execSync("bun run build", { cwd: ui, stdio: "inherit" });
  execSync("cargo build -p veloce", { cwd, stdio: "inherit", env });
  // The MCP server of the tests of the Settings page.
  execSync("cargo build -p veloce-mcp --example mcp-test-server", { cwd, stdio: "inherit", env });
}
