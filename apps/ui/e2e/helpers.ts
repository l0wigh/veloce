import type { Page } from "@playwright/test";
import { chmodSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, type Veloce } from "./veloce";

/** From any screen: a new conversation with `bot`, in the default folder. */
export async function newConversation(page: Page, bot: string) {
  await page.goto("/new");
  await page.getByRole("radio", { name: bot }).check({ force: true });
  await page.getByRole("button", { name: "Start the conversation" }).click();
  await expect(page).toHaveURL(/\/c\/\d+$/);
}

export async function say(page: Page, bot: string, text: string) {
  await page.getByRole("textbox", { name: `Message ${bot}` }).fill(text);
  await page.getByRole("button", { name: "Send" }).click();
}

/** Opens the waiting request from its toast; gives the window. */
export async function look(page: Page) {
  await page.getByRole("button", { name: "Look at the request" }).click();
  const request = page.getByRole("dialog", { name: "Your permission is needed" });
  await expect(request).toBeVisible();
  return request;
}

export const write = (path: string, content: string) =>
  `!call write ${JSON.stringify({ path, content })}`;

/** A `vibe-acp` that says its version and answers `/usage` as Vibe does (never Mistral). */
const vibeAcp = (usage: string) => `#!/bin/sh
if [ "$1" = "--version" ]; then echo "vibe-acp 9.9.9"; exit 0; fi
n=0
while read line; do
  n=$((n+1))
  case $n in
    1) echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}';;
    2) echo '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}';;
    3) case $line in *"/usage"*)
         if [ -n "$VIBE_FAKE_RUNS" ]; then echo run >> "$VIBE_FAKE_RUNS"; fi
         ;;
       esac
       echo '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"${usage}"}}}}';
       echo '{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}';;
  esac
done
`;

/** Only the fake program is in the PATH; its sign-in files are in the home of the test. */
export function putVibe(veloce: Veloce, usage: string, signedIn = true) {
  const dir = join(veloce.home, ".local/bin");
  const runs = join(veloce.root, "vibe-runs");
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "vibe-acp"), vibeAcp(usage));
  chmodSync(join(dir, "vibe-acp"), 0o755);
  if (signedIn) {
    const vibeHome = join(veloce.home, ".config/veloce/mistral-vibe");
    mkdirSync(vibeHome, { recursive: true });
    writeFileSync(join(vibeHome, "oidc_tokens.json"), '{"secret":"tok-private-0123"}');
  }
  veloce.extraEnv = { PATH: `${dir}:/usr/bin:/bin`, VIBE_FAKE_RUNS: runs };
  return runs;
}
