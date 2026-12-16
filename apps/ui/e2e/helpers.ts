import type { Page } from "@playwright/test";
import { expect } from "./veloce";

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

export const write = (path: string, content: string) =>
  `!call write ${JSON.stringify({ path, content })}`;
