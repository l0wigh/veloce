// The list of conversations and what each one is doing.
import type { Conversation } from "../proto/Conversation";
import type { ConversationState } from "../proto/ConversationState";
import type { Effort } from "../proto/Effort";
import type { RpcClient } from "../rpc/client";
import type { Notification } from "../rpc/methods";
import type { ModelChoice } from "../ui/models";
import type { ChatStore } from "./chats.svelte";

export class ConversationStore {
  /** Most recent first. */
  list = $state<Conversation[]>([]);
  loaded = $state(false);
  states = $state<Record<number, ConversationState>>({});
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private readonly client: RpcClient,
    private readonly chats: ChatStore,
    /** What was kept for a deleted conversation is dropped. */
    private readonly deleted: (id: number) => void = () => {},
  ) {
    client.onNotification((n) => this.hear(n));
    client.onReady(() => void this.sync());
  }

  get(id: number): Conversation | undefined {
    return this.list.find((c) => c.id === id);
  }

  state(id: number): ConversationState {
    return this.states[id] ?? "idle";
  }

  async refresh() {
    const list = await this.client.call("conversation.list");
    // Deleted unheard of: from the command line, or while disconnected.
    const gone = this.list.filter((c) => !list.some((l) => l.id === c.id));
    this.list = list;
    this.loaded = true;
    gone.forEach((c) => this.deleted(c.id));
  }

  async create(bot: string, folder?: string, model?: ModelChoice) {
    const created = await this.client.call("conversation.create", { bot, folder, ...model });
    await this.refresh();
    return created;
  }

  async rename(id: number, title: string) {
    this.replace(await this.client.call("conversation.rename", { conversation: id, title }));
  }

  /** The server closes the conversation, abandoning its turn: the chat reopens it. */
  async setFolder(id: number, folder: string | null) {
    this.replace(await this.client.call("conversation.set_folder", { conversation: id, folder }));
  }

  async setReasoning(id: number, reasoning: Effort | null) {
    this.replace(
      await this.client.call("conversation.set_reasoning", { conversation: id, reasoning }),
    );
  }

  /** `undefined` for the bot's. The server closes the conversation, as for a folder. */
  async setModel(id: number, model: ModelChoice | undefined) {
    this.replace(
      await this.client.call("conversation.set_model", { conversation: id, ...model }),
    );
  }

  async setPlan(id: number, plan: boolean) {
    this.replace(await this.client.call("conversation.set_plan", { conversation: id, plan }));
  }

  /** The human approves the proposal of this version: the server turns the mode off and tells the bot. */
  async approvePlan(id: number, version: number) {
    this.replace(await this.client.call("plan.approve", { conversation: id, version }));
  }

  /** The human closes the plan the bot reported on. */
  async finishPlan(id: number) {
    this.replace(await this.client.call("plan.finish", { conversation: id }));
  }

  async remove(id: number) {
    // Forgotten first, so that `closed` does not reopen it.
    this.chats.forget(id);
    await this.client.call("conversation.delete", { conversation: id });
    this.drop(id);
  }

  private drop(id: number) {
    delete this.states[id];
    this.list = this.list.filter((c) => c.id !== id);
    this.deleted(id);
  }

  clear() {
    this.list = [];
    this.states = {};
    this.loaded = false;
  }

  private replace(conversation: Conversation) {
    this.list = this.list.map((c) => (c.id === conversation.id ? conversation : c));
    const view = this.chats.views[conversation.id];
    if (view) view.conversation = conversation;
  }

  private async sync() {
    await this.refresh().catch(() => {});
    if (!this.client.can("activity.subscribe")) return;
    const activities = await this.client.call("activity.subscribe").catch(() => []);
    this.states = {};
    for (const a of activities) this.set(a.conversation, a.state);
  }

  private set(id: number, state: ConversationState) {
    this.states[id] = state;
    // The details of a request only come with the conversation's events.
    if (state === "permission") this.chats.open(id);
  }

  /** The list again, and the open conversation with it. */
  private async mirror(id: number) {
    await this.refresh().catch(() => {});
    const fresh = this.get(id);
    const view = this.chats.views[id];
    if (fresh && view?.conversation) view.conversation = fresh;
  }

  /** Titles, previews and order change at the end of the turns. */
  private soon() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.refresh().catch(() => {}), 300);
  }

  private hear(n: Notification) {
    if (n.method === "conversations_deleted") {
      n.params.conversations.forEach((id) => this.drop(id));
    } else if (n.method === "activity") {
      this.set(n.params.conversation, n.params.state);
      if (n.params.state === "idle" || !this.get(n.params.conversation)) this.soon();
    } else if (n.method === "closed") {
      this.soon();
    } else if (n.method === "event") {
      const type = n.params.type;
      // The mode itself may have changed with the plan (approved from another device).
      if (type === "plan") void this.mirror(n.params.conversation);
      if (["user_message", "message_end", "cancelled", "error"].includes(type)) this.soon();
    }
  }
}
