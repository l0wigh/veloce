// The application's stores, wired to the server that serves the page.
import { reloadForNewVersion } from "../pwa";
import { RpcClient } from "../rpc/client";
import { BotStore } from "./bots.svelte";
import { ChatStore } from "./chats.svelte";
import { ConversationStore } from "./conversations.svelte";
import { DraftStore } from "./drafts.svelte";
import { ProcessStore } from "./processes.svelte";
import { SessionStore } from "./session.svelte";
import { UpdateStore } from "./update.svelte";

export const client = new RpcClient({
  url: () => `${location.protocol === "https:" ? "wss:" : "ws:"}//${location.host}/ws`,
});
export const chats = new ChatStore(client);
export const drafts = new DraftStore();
export const conversations = new ConversationStore(client, chats, (id) => drafts.discard(id));
export const bots = new BotStore(client);
export const updates = new UpdateStore(client, reloadForNewVersion);
export const processes = new ProcessStore(client);
export const session = new SessionStore(client, undefined, () => {
  chats.clear();
  conversations.clear();
  bots.clear();
  updates.clear();
  processes.clear();
  drafts.clear();
});

export { prefs } from "./prefs.svelte";
export { ui } from "./ui.svelte";
export type { ChatView, Pending } from "./chats.svelte";
