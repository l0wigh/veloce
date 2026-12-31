// A real `veloce serve` with a throwaway home, and the browsers that use it.
// Every page is watched: a console error, an uncaught exception or a refusal of
// the Content-Security-Policy fails the test.
import {
  test as base,
  expect,
  type BrowserContext,
  type BrowserContextOptions,
  type Page,
} from "@playwright/test";
import { execFile, spawn, type ChildProcess } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { promisify } from "node:util";

export { expect };

/** Where cargo builds: `E2E_TARGET`, or the `target` of the repository. */
export const TARGET = process.env.E2E_TARGET ?? resolve(import.meta.dirname, "../../../target");
export const BINARY = join(TARGET, "debug/veloce");
/** The MCP server of the tests, built with it. */
export const MCP_SERVER = join(TARGET, "debug/examples/mcp-test-server");
const RESERVED = 7878;

export const PHONE: BrowserContextOptions = {
  viewport: { width: 390, height: 780 },
  isMobile: true,
  hasTouch: true,
  deviceScaleFactor: 1,
  userAgent:
    "Mozilla/5.0 (Linux; Android 16) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0 Mobile Safari/537.36",
};
export const DESKTOP: BrowserContextOptions = { viewport: { width: 1280, height: 800 } };

async function freePort(): Promise<number> {
  for (;;) {
    const port = await new Promise<number>((done, failed) => {
      const server = createServer().once("error", failed);
      server.listen(0, "127.0.0.1", () => {
        const { port } = server.address() as AddressInfo;
        server.close(() => done(port));
      });
    });
    if (port !== RESERVED) return port;
  }
}

/** The configuration with one trial provider. */
export const MOCK = `[providers.mock]\nkind = "mock"\n`;

/** A bot file for the trial provider. */
export function bot(name: string, policy = "smart", tools = `["read", "write", "edit"]`) {
  return `name = "${name}"\nprovider = "mock"\nmodel = "mock"\ntools = ${tools}\npolicy = "${policy}"\n`;
}

export class Veloce {
  readonly root = mkdtempSync(join(tmpdir(), "veloce-e2e-"));
  /** `HOME` of the server; `VELOCE_HOME` is beside it. */
  readonly home = join(this.root, "home");
  readonly data = join(this.root, "veloce");
  port = 0;
  log = "";
  /** More variables for the server and the command line, set before `install`. */
  extraEnv: Record<string, string> = {};
  private child: ChildProcess | undefined;

  get url() {
    return `http://127.0.0.1:${this.port}`;
  }

  private get env() {
    // No display: `veloce open` prints its link instead of starting a browser.
    return {
      PATH: process.env.PATH,
      HOME: this.home,
      VELOCE_HOME: this.data,
      XDG_CACHE_HOME: join(this.root, "cache"),
      LANG: "C.UTF-8",
      NO_COLOR: "1",
      // Never the real installers: a test that installs gives its own script.
      VELOCE_TEST_CLAUDE_INSTALLER_FILE: join(this.root, "no-installer"),
      VELOCE_TEST_VIBE_INSTALLER_FILE: join(this.root, "no-installer"),
      ...this.extraEnv,
    };
  }

  async install(bots: Record<string, string> = {}, config = MOCK) {
    this.port = await freePort();
    mkdirSync(this.home, { recursive: true });
    mkdirSync(join(this.data, "bots"), { recursive: true });
    writeFileSync(
      join(this.data, "config.toml"),
      `[web]\npublic_url = "${this.url}"\n\n${config}`,
    );
    for (const [name, text] of Object.entries(bots)) {
      writeFileSync(join(this.data, "bots", `${name}.toml`), text);
    }
    await this.start();
  }

  async start() {
    const child = spawn(BINARY, ["serve", "--listen", `127.0.0.1:${this.port}`], {
      cwd: this.home,
      env: this.env,
      stdio: ["ignore", "pipe", "pipe"],
    });
    child.stdout!.on("data", (d) => (this.log += d));
    child.stderr!.on("data", (d) => (this.log += d));
    this.child = child;
    await expect
      .poll(() => fetch(`${this.url}/health`).then((r) => r.status).catch(() => 0), {
        intervals: [20, 30, 50, 50, 100],
      })
      .toBe(200);
    if (child.exitCode !== null) throw new Error(`veloce serve stopped: ${this.log}`);
  }

  async stop() {
    const child = this.child;
    this.child = undefined;
    if (!child || child.exitCode !== null) return;
    const gone = new Promise((done) => child.once("exit", done));
    child.kill("SIGTERM");
    await gone;
  }

  async dispose() {
    await this.stop();
    rmSync(this.root, { recursive: true, force: true });
  }

  /** The command line, on the same installation. */
  async cli(...args: string[]): Promise<string> {
    const run = promisify(execFile);
    const { stdout } = await run(BINARY, args, { cwd: this.home, env: this.env });
    return stdout;
  }

  /** `veloce open`: the link for the browser of this computer. */
  async openLink(): Promise<string> {
    const out = await this.cli("open", "--port", String(this.port));
    return out.match(/http:\/\/\S+\/pair#c=\S+/)![0];
  }

  /** `veloce pair`: the link and the code for another device. */
  async pairing(): Promise<{ url: string; code: string }> {
    const out = await this.cli("pair", "--port", String(this.port));
    return {
      url: out.match(/http:\/\/\S+\/pair#c=\S+/)![0],
      code: out.match(/^\s+([A-Z0-9]{4}-[A-Z0-9]{4})\s*$/m)![1],
    };
  }

  /** One call with the token of the command line, to prepare a test. */
  async rpc<T = unknown>(method: string, params: unknown = {}): Promise<T> {
    const token = readFileSync(join(this.data, "serve.token"), "utf8").trim();
    const socket = new WebSocket(`ws://127.0.0.1:${this.port}/ws`);
    try {
      return await new Promise<T>((done, failed) => {
        const send = (id: number, method: string, params: unknown) =>
          socket.send(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
        socket.onopen = () => send(0, "auth", { token });
        socket.onerror = () => failed(new Error("WebSocket refused"));
        socket.onmessage = (e) => {
          const message = JSON.parse(String(e.data));
          if (message.id === 0) send(1, method, params);
          if (message.id !== 1) return;
          if (message.error) failed(new Error(message.error.message));
          else done(message.result as T);
        };
      });
    } finally {
      socket.close();
    }
  }
}

/** Refusals the protocol expects: not paired yet, wrong code, server stopped. */
const EXPECTED = [
  /Failed to load resource: the server responded with a status of (401|403|429)/,
  /Failed to load resource: net::ERR_CONNECTION_REFUSED/,
  /WebSocket connection to 'ws:\/\/127\.0\.0\.1:\d+\/ws' failed/,
];

export class Browsers {
  readonly problems: string[] = [];
  private contexts: BrowserContext[] = [];

  constructor(
    private readonly veloce: Veloce,
    private readonly make: (options: BrowserContextOptions) => Promise<BrowserContext>,
  ) {}

  /** A browser of its own (cookie, storage), not paired yet. */
  async open(options: BrowserContextOptions = DESKTOP): Promise<Page> {
    const context = await this.make({ baseURL: this.veloce.url, locale: "en-US", ...options });
    this.contexts.push(context);
    await context.exposeBinding("__violation", (_, text: string) => {
      this.problems.push(`CSP: ${text}`);
    });
    await context.addInitScript(() => {
      addEventListener("securitypolicyviolation", (e) => {
        (window as unknown as { __violation: (t: string) => void }).__violation(
          `${e.violatedDirective} ${e.blockedURI} ${e.sourceFile}:${e.lineNumber} ${e.sample}`,
        );
      });
    });
    context.on("console", (message) => {
      const text = message.text();
      if (message.type() !== "error" && message.type() !== "warning") return;
      if (!EXPECTED.some((e) => e.test(text))) this.problems.push(`${message.type()}: ${text}`);
    });
    context.on("weberror", (e) => this.problems.push(`uncaught: ${e.error().stack}`));
    return context.newPage();
  }

  /** A browser paired through the link of `veloce open`. */
  async paired(options: BrowserContextOptions = DESKTOP): Promise<Page> {
    const page = await this.open(options);
    await page.goto(await this.veloce.openLink());
    await expect(page.locator("nav")).toBeAttached();
    return page;
  }

  async close() {
    for (const context of this.contexts) await context.close().catch(() => {});
  }
}

export const test = base.extend<{ veloce: Veloce; browsers: Browsers }>({
  veloce: async ({}, use) => {
    const veloce = new Veloce();
    await use(veloce);
    await veloce.dispose();
  },
  browsers: async ({ browser, veloce }, use, info) => {
    const browsers = new Browsers(veloce, (options) => browser.newContext(options));
    await use(browsers);
    if (info.status !== info.expectedStatus) {
      await info.attach("serve.log", { body: veloce.log });
    }
    await browsers.close();
    expect(browsers.problems, "console, exception and CSP errors").toEqual([]);
  },
});
