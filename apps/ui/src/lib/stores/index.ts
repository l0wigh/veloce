// The application's stores, wired to the server that serves the page.
import { t as voiceWords } from "../../routes/chat/voiceMessages";
import { reloadForNewVersion } from "../pwa";
import { watchPush } from "../push";
import { router } from "../router/router.svelte";
import { RpcClient } from "../rpc/client";
import { showError } from "../ui/toast.svelte";
import { BotStore } from "./bots.svelte";
import { ChatStore, type Pending } from "./chats.svelte";
import { ConversationStore } from "./conversations.svelte";
import { CronStore } from "./cronjobs.svelte";
import { DraftStore } from "./drafts.svelte";
import { OverviewStore } from "./overview.svelte";
import { ProcessStore } from "./processes.svelte";
import { QuotaStore } from "./quotas.svelte";
import { SessionStore } from "./session.svelte";
import { UpdateStore } from "./update.svelte";
import { VoiceStore } from "./voice.svelte";

export const client = new RpcClient({
  url: () => `${location.protocol === "https:" ? "wss:" : "ws:"}//${location.host}/ws`,
});
watchPush(
  client,
  () => router.path,
  (path) => router.navigate(path),
);
export const chats = new ChatStore(client);
export const drafts = new DraftStore();
export const conversations = new ConversationStore(client, chats, (id) => drafts.discard(id));
export const bots = new BotStore(client);
export const overview = new OverviewStore(client);
export const updates = new UpdateStore(client, reloadForNewVersion);
export const processes = new ProcessStore(client);
export const quotas = new QuotaStore(client);
export const cronjobs = new CronStore(client);
export const voice = new VoiceStore(client, chats, {
  failed: showError,
  // Said aloud: in the language of now.
  words: () => ({ permission: voiceWords("say_permission"), question: voiceWords("say_question") }),
});
export const session = new SessionStore(client, undefined, () => {
  chats.clear();
  conversations.clear();
  bots.clear();
  overview.clear();
  updates.clear();
  processes.clear();
  quotas.clear();
  cronjobs.clear();
  drafts.clear();
  voice.clear();
});

/** Every request waiting for the user: told by the events, or by the tickets in the background. */
export function pendingRequests(): Pending[] {
  const told = chats.pending;
  const known = new Set(told.map((p) => `${p.conversation}/${p.callId}`));
  return [...told, ...overview.asked.filter((p) => !known.has(`${p.conversation}/${p.callId}`))];
}

export { prefs } from "./prefs.svelte";
export { ui } from "./ui.svelte";
export type { ChatView, Pending } from "./chats.svelte";
export { sidePanel, type SideTab } from "./sidePanel.svelte";
