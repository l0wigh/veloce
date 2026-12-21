import { chmodSync, mkdirSync, writeFileSync } from "node:fs";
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
  await page.goto("/settings");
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
  await page.goto("/settings");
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
