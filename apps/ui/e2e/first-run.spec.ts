// The first-run assistant, from the link of the installer to the first answer.
// `claude`, `vibe-acp`, the installer and the model services are all fake.
import type { BrowserContextOptions, Page } from "@playwright/test";
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fakeOpenAI } from "./fake-openai";
import { type Browsers, bot, DESKTOP, expect, PHONE, test, type Veloce } from "./veloce";

const LINK = "https://claude.ai/oauth/authorize?state=private-state-0123";
const GOOD = "good-code-0123#private-state-0123";

/** Signs in with `GOOD` only; says it is signed in once it did. */
const CLAUDE = `#!/bin/sh
if [ "$1" = "--version" ]; then echo "9.9.9 (Claude Code)"; exit 0; fi
if [ "$2" = "status" ]; then
  if [ -f "$HOME/claude-in" ]; then echo '{"loggedIn":true}'; else echo '{"loggedIn":false}'; fi
  exit 0
fi
if [ "$1" != "auth" ]; then exit 1; fi
echo run >> "$HOME/claude-runs"
printf 'Opening browser to sign in…\\nIf the browser did not open, visit:\\n%s\\nPaste code here if prompted > ' '${LINK}'
read -r code
if [ "$code" = '${GOOD}' ]; then touch "$HOME/claude-in"; exit 0; fi
echo "Couldn't log in: That code wasn't accepted. It may be expired."
exit 1
`;

/** The page is validated when the file \`validated\` appears in the home. */
const VIBE = `#!/bin/sh
if [ "$1" = "--version" ]; then echo "vibe-acp 9.9.9"; exit 0; fi
read -r line
echo '{"jsonrpc":"2.0","id":1,"result":{"authMethods":[{"id":"browser-auth-delegated"}]}}'
read -r line
echo '{"jsonrpc":"2.0","id":2,"result":{"_meta":{"browser-auth-delegated":{"attemptId":"a","expiresAt":"2099-01-01T00:00:00Z","userCode":"ABCD-EFG","verificationUriComplete":"https://auth.mistral.ai/device?user_code=ABCD-EFG"}}}}'
read -r line
while [ ! -f "$HOME/validated" ]; do sleep 0.1; done
echo '{"secret":"tok"}' > "$VIBE_HOME/oidc_tokens.json"
echo '{"jsonrpc":"2.0","id":3,"result":{"_meta":{"browser-auth-delegated":{"status":"completed"}}}}'
`;

function put(veloce: Veloce, name: string, text: string) {
  const dir = join(veloce.home, ".local/bin");
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, name), text);
  chmodSync(join(dir, name), 0o755);
}

/** Never a real program of this machine, nor its Ollama. */
async function install(veloce: Veloce, config = "", env: Record<string, string> = {}) {
  veloce.extraEnv = { PATH: `${join(veloce.home, ".local/bin")}:/usr/bin:/bin`, ...env };
  const ollama = config.includes("[providers.ollama]")
    ? ""
    : `[providers.ollama]\nkind = "openai"\nbase_url = "http://127.0.0.1:1/v1"\n`;
  await veloce.install({}, config + ollama);
}

const keyed = (url: string) =>
  `[providers.local]\nkind = "openai"\nbase_url = "${url}"\napi_key_env = "LOCAL_API_KEY"\n`;

async function begin(veloce: Veloce, browsers: Browsers, device: BrowserContextOptions) {
  const page = await browsers.open(device);
  await page.goto(await veloce.openLink());
  await expect(page).toHaveURL(/\/setup$/);
  return page;
}

const press = (page: Page, name: string | RegExp) => page.getByRole("button", { name }).click();

async function toLocal(page: Page) {
  await press(page, "Get started");
  await press(page, "Other providers");
  await press(page, /^local/);
}

async function giveKey(page: Page, key: string) {
  await page.getByLabel("API key", { exact: true }).fill(key);
  await press(page, "Check and connect");
}

/** Nothing sticks out, and the keys at the bottom are on the screen. */
async function fits(page: Page) {
  const wide = await page.evaluate(() => {
    const limit = document.documentElement.clientWidth;
    return [...document.querySelectorAll(".setup *")]
      .filter((e) => {
        const box = e.getBoundingClientRect();
        return box.width > 0 && !e.closest("pre, .visually-hidden") && (box.right > limit + 1 || box.left < -1);
      })
      .map((e) => `${e.tagName}.${e.className}: ${e.textContent?.trim().slice(0, 40)}`);
  });
  expect(wide).toEqual([]);
  const later = page.getByRole("button", { name: /^(Later|Plus tard)$/ });
  await expect(later).toBeInViewport({ ratio: 1 });
}

for (const [name, device] of [["phone", PHONE], ["desktop", DESKTOP]] as const) {
  test(`from no bot to the first answer with a key (${name})`, async ({ veloce, browsers }) => {
    const service = await fakeOpenAI("sk-test-good-key");
    try {
      await install(veloce, keyed(service.url));
      const page = await begin(veloce, browsers, device);
      await toLocal(page);
      await expect(page.getByRole("button", { name: "Continue" })).toBeDisabled();

      await giveKey(page, "sk-test-wrong-key");
      await expect(page.getByText("The service refused this key.")).toBeVisible();
      const env = join(veloce.data, "env");
      expect(existsSync(env) ? readFileSync(env, "utf8") : "").not.toContain("sk-test");

      await giveKey(page, "sk-test-good-key");
      await expect(page.getByText("Key checked and saved.")).toBeVisible();
      await press(page, "Continue");

      await page.getByLabel("Name of the bot").fill("My Helper");
      await press(page, "Create and start");
      await expect(page).toHaveURL(/\/c\/\d+$/);
      await expect(page.getByText("Hello! I’m My-Helper.")).toBeVisible();
      await press(page, "Introduce yourself and tell me what you can do");
      await expect(page.getByText("Hello from the fake model.")).toBeVisible();
      await expect(page.getByText("Hello! I’m My-Helper.")).toHaveCount(0);
      const file = readFileSync(join(veloce.data, "bots", "My-Helper.toml"), "utf8");
      expect(file).toContain('provider = "local"');
      expect(await page.evaluate(() => JSON.stringify({ ...localStorage }))).not.toContain("sk-test");

      // The home screen then has the rest, until it is put away.
      await page.goto("/");
      const card = page.getByRole("region", { name: "Finish setup" });
      await expect(card).toBeVisible();
      await card.getByRole("button", { name: "Hide" }).click();
      await expect(card).toHaveCount(0);
      await page.reload();
      await expect(page.getByText("My-Helper").first()).toBeAttached();
      await expect(card).toHaveCount(0);
    } finally {
      service.close();
    }
  });
}

test("a Claude subscription: a link, a wrong code, then the good one", async ({ veloce, browsers }) => {
  put(veloce, "claude", CLAUDE);
  await install(veloce);
  const page = await begin(veloce, browsers, PHONE);
  await press(page, "Get started");
  await press(page, /^Claude/);
  await press(page, "Connect my Claude account");
  const link = page.getByRole("link", { name: /Open Claude/ });
  await expect(link).toHaveAttribute("href", LINK);
  await expect(link).toHaveAttribute("target", "_blank");
  await expect(link).toHaveAttribute("rel", /noopener/);

  // A phone may reload the page while the human is at Claude.
  await page.reload();
  await expect(link).toHaveAttribute("href", LINK);
  const runs = () => readFileSync(join(veloce.home, "claude-runs"), "utf8").trim().split("\n").length;
  expect(runs()).toBe(1);

  await page.getByLabel("Code shown by Claude").fill("wrong-code-0123");
  await press(page, "Confirm");
  await expect(page.getByText("This code was refused.")).toBeVisible();
  await press(page, "Get a new link");
  await page.getByLabel("Code shown by Claude").fill(GOOD);
  await press(page, "Confirm");
  await expect(page.getByText("Claude is connected.")).toBeVisible();
  expect(runs()).toBe(2);
  await press(page, "Continue");
  await expect(page).toHaveURL(/\/setup\/bot$/);

  for (const secret of ["good-code", "private-state", "wrong-code"]) {
    expect(veloce.log).not.toContain(secret);
    const kept = await page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }]));
    expect(kept).not.toContain(secret);
  }
});

test("a Mistral subscription: a code to confirm, none to paste", async ({ veloce, browsers }) => {
  put(veloce, "vibe-acp", VIBE);
  await install(veloce);
  const page = await begin(veloce, browsers, PHONE);
  await press(page, "Get started");
  await press(page, /^Mistral Included/);
  await press(page, "Connect my Mistral account");
  await expect(page.getByText("ABCD-EFG", { exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: /Open Mistral/ })).toHaveAttribute(
    "href",
    "https://auth.mistral.ai/device?user_code=ABCD-EFG",
  );
  await expect(page.getByRole("textbox")).toHaveCount(0);
  writeFileSync(join(veloce.home, "validated"), "");
  await expect(page.getByText("Mistral is connected.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Continue" })).toBeEnabled();
});

test("a missing program is installed from the assistant", async ({ veloce, browsers }) => {
  const script = join(veloce.root, "install.sh");
  writeFileSync(
    script,
    `echo "downloading claude"\nsleep 1\nmkdir -p "$HOME/.local/bin"\ncat > "$HOME/.local/bin/claude" <<'EOF'\n${CLAUDE}EOF\nchmod 755 "$HOME/.local/bin/claude"\n`,
  );
  await install(veloce, "", {
    VELOCE_TEST_CLAUDE_INSTALLER_FILE: script,
    VELOCE_TEST_CLAUDE_INSTALLER_SHELL: "sh",
  });
  const page = await begin(veloce, browsers, PHONE);
  await press(page, "Get started");
  await press(page, /^Claude/);
  await page.getByRole("button", { name: "Install", exact: true }).click();
  await expect(page.getByText("Installing the program.")).toBeVisible();
  await press(page, "Connect my Claude account");
  await expect(page.getByRole("link", { name: /Open Claude/ })).toBeVisible();
});

test("Ollama is only offered when it runs with a model", async ({ veloce, browsers }) => {
  await install(veloce);
  const page = await begin(veloce, browsers, DESKTOP);
  await press(page, "Get started");
  await expect(page.getByRole("button", { name: /^Anthropic/ })).toBeVisible();
  await press(page, "Other providers");
  await press(page, "I do not know what to choose");
  await page.waitForTimeout(2500);
  await expect(page.locator(".setup")).not.toContainText(/ollama|local model/i);
});

test("a running Ollama leads to a bot without any key", async ({ veloce, browsers }) => {
  const service = await fakeOpenAI(null);
  try {
    await install(veloce, `[providers.ollama]\nkind = "openai"\nbase_url = "${service.url}"\n`);
    const page = await begin(veloce, browsers, PHONE);
    await press(page, "Get started");
    await press(page, /^Ollama/);
    await page.getByRole("radio", { name: /tiny-model/ }).click();
    await press(page, "Continue");
    await press(page, "Create and start");
    await expect(page).toHaveURL(/\/c\/\d+$/);
    const file = readFileSync(join(veloce.data, "bots", "velo.toml"), "utf8");
    expect(file).toContain('model = "tiny-model"');
  } finally {
    service.close();
  }
});

test("later, then back to the same step", async ({ veloce, browsers }) => {
  await install(veloce);
  const page = await begin(veloce, browsers, PHONE);
  await press(page, "Get started");
  await press(page, /^Anthropic/);
  await expect(page).toHaveURL(/\/setup\/connect$/);
  await press(page, "Later");
  await expect(page).toHaveURL(/\/$/);
  // Not brought back by force.
  await page.reload();
  await press(page, "Resume setup");
  await press(page, "Resume at: Connect");
  await expect(page.getByRole("heading", { name: "Connect Anthropic with an API key" })).toBeVisible();
  // The back key of the browser goes one step back.
  await press(page, "Back");
  await expect(page).toHaveURL(/\/setup\/choose$/);
  await page.goBack();
  await expect(page).toHaveURL(/\/setup\/connect$/);
});

test("the AI is changed when the first message fails", async ({ veloce, browsers }) => {
  const broken = await fakeOpenAI("sk-test-good-key", { chat: true });
  const works = await fakeOpenAI(null);
  try {
    await install(
      veloce,
      keyed(broken.url) + `[providers.ollama]\nkind = "openai"\nbase_url = "${works.url}"\n`,
    );
    const page = await begin(veloce, browsers, PHONE);
    await toLocal(page);
    await giveKey(page, "sk-test-good-key");
    await press(page, "Continue");
    await press(page, "Create and start");
    await press(page, "Help me organize my week");
    await expect(page.getByText(/no credit left/)).toBeVisible();
    const address = page.url();
    await press(page, "Change AI");
    await press(page, /^Ollama/);
    await press(page, "Continue");
    await press(page, "Use this model");
    await expect(page).toHaveURL(address);
    await press(page, "Try again");
    await expect(page.getByText("Hello from the fake model.")).toBeVisible();
    await expect(page.getByRole("button", { name: "Change AI" })).toHaveCount(0);
  } finally {
    broken.close();
    works.close();
  }
});

/** With the keyed service: up to the first conversation. */
async function toChat(veloce: Veloce, browsers: Browsers) {
  const page = await begin(veloce, browsers, PHONE);
  await toLocal(page);
  await giveKey(page, "sk-test-good-key");
  await press(page, "Continue");
  await press(page, "Create and start");
  await expect(page).toHaveURL(/\/c\/\d+$/);
  return page;
}

test("once done, neither the back key nor another tab leads to a second bot", async ({ veloce, browsers }) => {
  const service = await fakeOpenAI("sk-test-good-key");
  try {
    await install(veloce, keyed(service.url));
    const first = await begin(veloce, browsers, PHONE);
    await press(first, "Get started");
    const page = await first.context().newPage();
    await page.goto("/setup/choose");
    await press(page, "Other providers");
    await press(page, /^local/);
    await giveKey(page, "sk-test-good-key");
    await press(page, "Continue");
    await press(page, "Create and start");
    await expect(page).toHaveURL(/\/c\/\d+$/);
    const chat = page.url();
    // The tab left at the choice follows.
    await expect(first).toHaveURL(chat);
    await page.goBack();
    await expect(page).toHaveURL(chat);
    await page.goto("/setup");
    await expect(page).toHaveURL(chat);
    await page.goto("/");
    await expect(page.getByRole("region", { name: "Finish setup" })).toBeVisible();
  } finally {
    service.close();
  }
});

test("changing the AI can be given up, and leaves nothing behind", async ({ veloce, browsers }) => {
  const service = await fakeOpenAI("sk-test-good-key", { chat: true });
  try {
    await install(veloce, keyed(service.url));
    const page = await toChat(veloce, browsers);
    const chat = page.url();
    await press(page, "Help me organize my week");
    for (const leave of ["Back", "Later", "Leave the setup"]) {
      await press(page, "Change AI");
      await expect(page).toHaveURL(/\/setup\/choose$/);
      await press(page, leave);
      await expect(page).toHaveURL(chat);
    }
    await press(page, "Change AI");
    await expect(page).toHaveURL(/\/setup\/choose$/);
    await page.goBack();
    await expect(page).toHaveURL(chat);
    // Everything is deleted: the assistant makes a bot again.
    await veloce.rpc("conversation.delete", { conversation: Number(chat.split("/").pop()) });
    await veloce.rpc("bot.delete", { bot: "velo", data: false });
    await page.goto("/");
    await press(page, "Resume setup");
    await toLocal(page);
    await press(page, "Continue");
    await expect(page.getByLabel("Name of the bot")).toBeVisible();
  } finally {
    service.close();
  }
});

test("the keyboard and the screen reader follow each step", async ({ veloce, browsers }) => {
  const service = await fakeOpenAI("sk-test-good-key");
  try {
    await install(veloce, keyed(service.url));
    const page = await begin(veloce, browsers, DESKTOP);
    const title = page.getByRole("heading", { level: 1 });
    await expect(title).toBeFocused();
    await press(page, "Get started");
    await expect(title).toBeFocused();
    await press(page, "Other providers");
    await press(page, /^local/);
    await expect(title).toBeFocused();
    const key = page.getByLabel("API key", { exact: true });
    await key.fill("sk-test-wrong-key");
    await key.press("Enter");
    await expect(page.getByText("The service refused this key.")).toBeVisible();
    await expect(key).toBeFocused();
    await key.fill("sk-test-good-key");
    await key.press("Enter");
    await expect(page.locator(":focus")).toContainText("Key checked and saved.");
    await press(page, "Continue");
    await expect(title).toBeFocused();
    const radios = page.getByRole("radiogroup", { name: "Personality" }).getByRole("radio");
    await radios.first().focus();
    await page.keyboard.press("ArrowDown");
    await expect(radios.nth(1)).toBeFocused();
    await expect(radios.nth(1)).toBeChecked();
    await expect(radios.first()).toHaveAttribute("tabindex", "-1");
  } finally {
    service.close();
  }
});

test("a lost server is told, and nothing typed is lost", async ({ veloce, browsers }) => {
  await install(veloce);
  const page = await begin(veloce, browsers, PHONE);
  await press(page, "Get started");
  await press(page, /^Anthropic/);
  await page.getByLabel("API key", { exact: true }).fill("sk-typed");
  await veloce.stop();
  await expect(page.getByText("Reconnecting to the server…")).toBeVisible();
  await expect(page.getByRole("button", { name: "Check and connect" })).toBeDisabled();
  await veloce.start();
  await expect(page.getByText("Reconnecting to the server…")).toHaveCount(0, { timeout: 30_000 });
  await expect(page.getByLabel("API key", { exact: true })).toHaveValue("sk-typed");
  await expect(page.getByRole("button", { name: "Check and connect" })).toBeEnabled();
});

test("an install that already has bots sees none of it", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await expect(page).toHaveURL(/\/$/);
  await expect(page.getByText(/Finish setup|Setup incomplete|Resume/)).toHaveCount(0);
});

for (const [name, device] of [
  ["phone", PHONE],
  ["phone, keyboard open", { ...PHONE, viewport: { width: 390, height: 420 } }],
  ["small phone", { ...PHONE, viewport: { width: 320, height: 568 } }],
  ["desktop", DESKTOP],
] as const) {
  for (const theme of ["Sombre", "Clair"]) {
    test(`every step fits, without a word of terminal (${name}, ${theme})`, async ({ veloce, browsers }) => {
      const service = await fakeOpenAI("sk-test-good-key");
      put(veloce, "claude", CLAUDE);
      try {
        await install(veloce, keyed(service.url));
        const page = await begin(veloce, browsers, { ...device, locale: "fr-FR", reducedMotion: "reduce" });
        const shot = async (step: string) => {
          if (process.env.SETUP_SHOTS) {
            await page.screenshot({
              path: join(process.env.SETUP_SHOTS, `${name}-${theme}-${step}.png`.replace(/[ ,]+/g, "-")),
            });
          }
          await expect(page.locator(".setup")).not.toContainText(/terminal|veloce login|commande à/i);
        };
        await press(page, theme);
        await shot("1-welcome");
        await press(page, "Commencer");
        await press(page, "Autres fournisseurs");
        await fits(page);
        await shot("2-choose");
        await press(page, /^Claude/);
        await page.getByRole("button", { name: /compte Claude/ }).click();
        await expect(page.getByRole("link", { name: /Ouvrir Claude/ })).toBeVisible();
        await fits(page);
        await shot("3-claude");
        await press(page, "Retour");
        await press(page, "Autres fournisseurs");
        await press(page, /^local/);
        await fits(page);
        await page.getByLabel("Clé API", { exact: true }).fill("sk-test-good-key");
        await page.getByLabel("Clé API", { exact: true }).press("Enter");
        await expect(page.getByRole("button", { name: "Continuer" })).toBeEnabled();
        await fits(page);
        await shot("3-key");
        await press(page, "Continuer");
        await expect(page.getByText("big-model")).toBeVisible();
        await fits(page);
        await shot("4-bot");
      } finally {
        service.close();
      }
    });
  }
}
