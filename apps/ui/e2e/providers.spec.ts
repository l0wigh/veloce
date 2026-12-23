import { chmodSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { bot, expect, PHONE, test, type Veloce } from "./veloce";

/** A `claude` that says whether it is signed in, and names an account. */
const claude = (signedIn: boolean) =>
  `#!/bin/sh
if [ "$1" = "--version" ]; then echo "9.9.9 (Claude Code)"; exit 0; fi
echo '{"loggedIn":${signedIn},"email":"private-person@example.com"}'
`;

/** Never the real installer, nor the real home, nor a real `claude`. */
function fake(veloce: Veloce, script: string) {
  const file = join(veloce.root, "install.sh");
  writeFileSync(file, script);
  veloce.extraEnv = {
    PATH: `${join(veloce.home, ".local/bin")}:/usr/bin:/bin`,
    VELOCE_TEST_CLAUDE_INSTALLER_FILE: file,
    VELOCE_TEST_CLAUDE_INSTALLER_SHELL: "sh",
  };
}

function putClaude(veloce: Veloce, signedIn: boolean) {
  const dir = join(veloce.home, ".local/bin");
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "claude"), claude(signedIn));
  chmodSync(join(dir, "claude"), 0o755);
}

const INSTALLER = `echo "downloading claude"
sleep 1
mkdir -p "$HOME/.local/bin"
cat > "$HOME/.local/bin/claude" <<'EOF'
${claude(false)}EOF
chmod 755 "$HOME/.local/bin/claude"
echo "claude installed"
`;

test("a missing claude is installed from Settings with the fake installer", async ({
  veloce,
  browsers,
}) => {
  fake(veloce, INSTALLER);
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings/providers");
  const card = page.locator(".card", { hasText: "Claude Code" });
  await expect(card.getByText("Program missing")).toBeVisible();
  await expect(card.getByText("is not installed on the computer")).toBeVisible();
  // A key is missing for the others: not connected, not "problem".
  await expect(page.locator(".card", { hasText: "Anthropic" }).getByText("Not connected")).toBeVisible();

  await card.getByRole("button", { name: "Install" }).click();
  await expect(card.getByRole("button", { name: "Installing…" })).toBeDisabled();
  await expect(card.getByText("downloading claude")).toBeVisible();
  await expect(card.getByText("Claude Code is installed.")).toBeVisible();
  // Installed, not signed in: the command of the sign-in is shown.
  await expect(card.getByText("Not connected")).toBeVisible();
  await expect(card.getByText("veloce login claude")).toBeVisible();
  expect(veloce.log).not.toContain("private-person");

  // The same through the protocol: nothing about the account.
  const status = JSON.stringify(await veloce.rpc("providers.status"));
  expect(status).not.toContain("private-person");
  expect(status).toContain("9.9.9");
});

test("a signed-in claude shows as connected", async ({ veloce, browsers }) => {
  fake(veloce, INSTALLER);
  await veloce.install({ atlas: bot("atlas") });
  putClaude(veloce, true);
  const page = await browsers.paired(PHONE);
  await page.goto("/settings/providers");
  const card = page.locator(".card", { hasText: "Claude Code" });
  await expect(card.getByText("Connected")).toBeVisible();
  await expect(card.getByText("Version 9.9.9 (Claude Code)")).toBeVisible();
  await expect(card.getByRole("button", { name: "Install" })).toHaveCount(0);
  await expect(card.getByText("veloce login claude")).toHaveCount(0);
});

test("a second installation is refused while one runs", async ({ veloce }) => {
  fake(veloce, `sleep 3\nmkdir -p "$HOME/.local/bin"\n`);
  await veloce.install({ atlas: bot("atlas") });
  expect(await veloce.rpc("providers.install", { provider: "claude-code" })).toEqual({
    started: true,
  });
  await expect(veloce.rpc("providers.install", { provider: "claude-code" })).rejects.toThrow(
    /already running/,
  );
  await expect(veloce.rpc("providers.install", { provider: "anthropic" })).rejects.toThrow(
    /only Claude Code/,
  );
});

/** A `vibe-acp` that says its version and answers `/usage` as Vibe does (never Mistral). */
const vibeAcp = (usage: string) => `#!/bin/sh
if [ "$1" = "--version" ]; then echo "vibe-acp 9.9.9"; exit 0; fi
n=0
while read line; do
  n=$((n+1))
  case $n in
    1) echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}';;
    2) echo '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}';;
    3) echo '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"${usage}"}}}}'
       echo '{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}';;
  esac
done
`;

/** Only the fake program is in the PATH; its sign-in files are in the home of the test. */
function putVibe(veloce: Veloce, usage: string, signedIn = true) {
  const dir = join(veloce.home, ".local/bin");
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "vibe-acp"), vibeAcp(usage));
  chmodSync(join(dir, "vibe-acp"), 0o755);
  if (signedIn) {
    const vibeHome = join(veloce.home, ".config/veloce/mistral-vibe");
    mkdirSync(vibeHome, { recursive: true });
    writeFileSync(join(vibeHome, "oidc_tokens.json"), '{"secret":"tok-private-0123"}');
  }
  veloce.extraEnv = { PATH: `${dir}:/usr/bin:/bin` };
}

test("Vibe shows its allowance once read, and its warnings", async ({ veloce, browsers }) => {
  putVibe(veloce, "Vibe plan: 12% used, resets on 22 Jan 2027.");
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings/providers");
  const card = page.locator(".card", { hasText: "Mistral (Vibe)" });
  await expect(card.getByText("Connected")).toBeVisible();
  await expect(card.getByText("Version vibe-acp 9.9.9")).toBeVisible();
  // Read in the background: it shows at the refresh that follows.
  await expect(card.getByText("Vibe allowance: 12% used, resets on 22 Jan 2027")).toBeVisible({
    timeout: 20_000,
  });
  await expect(card.getByRole("button", { name: "Install" })).toHaveCount(0);
  await expect(card.getByText("veloce login mistral-vibe")).toHaveCount(0);
  await expect(card.getByRole("alert")).toHaveCount(0);
  expect(JSON.stringify(await veloce.rpc("providers.status"))).not.toContain("tok-private");
});

test("Vibe used up warns that its bots are paused", async ({ veloce, browsers }) => {
  putVibe(veloce, "Vibe plan: 100% used, resets on 3 Feb 2027. Vibe Code is paused until it resets.");
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings/providers");
  const card = page.locator(".card", { hasText: "Mistral (Vibe)" });
  await expect(card.getByRole("alert")).toContainText("Allowance used up", { timeout: 20_000 });
  await expect(card.getByText("Vibe allowance: 100% used, resets on 3 Feb 2027")).toBeVisible();
});

test("Vibe not signed in shows its command, and without its program an Install button", async ({
  veloce,
  browsers,
}) => {
  putVibe(veloce, "unused", false);
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings/providers");
  const card = page.locator(".card", { hasText: "Mistral (Vibe)" });
  await expect(card.getByText("Not connected")).toBeVisible();
  await expect(card.getByText("veloce login mistral-vibe")).toBeVisible();
  // Now the program is gone from the PATH.
  rmSync(join(veloce.home, ".local/bin/vibe-acp"));
  await page.reload();
  const missing = page.locator(".card", { hasText: "Mistral (Vibe)" });
  await expect(missing.getByText("Program missing")).toBeVisible();
  await expect(missing.getByText("The “vibe-acp” program is not installed")).toBeVisible();
  await expect(missing.getByText("official installer of Mistral")).toBeVisible();
  await expect(missing.getByRole("button", { name: "Install" })).toBeEnabled();
  // Claude Code has its own card, with its own button.
  const claude = page.locator(".card", { hasText: "Claude Code" });
  await expect(claude.getByText("The “claude” program is not installed")).toBeVisible();
});
