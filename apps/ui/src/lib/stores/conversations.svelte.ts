// The list of conversations and what each one is doing.
import type { Conversation } from "../proto/Conversation";
import type { ConversationState } from "../proto/ConversationState";
import type { Effort } from "../proto/Effort";
import type { GoalPhase } from "../proto/GoalPhase";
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

  /** The server also turns plan mode off and pauses a goal. */
  async setCopilot(id: number, copilot: boolean) {
    this.replace(await this.client.call("conversation.set_copilot", { conversation: id, copilot }));
  }

  /** The human approves the proposal of this version: the server turns the mode off and tells the bot. */
  async approvePlan(id: number, version: number) {
    this.replace(await this.client.call("plan.approve", { conversation: id, version }));
  }

  /** The human closes the plan the bot reported on. */
  async finishPlan(id: number) {
    this.replace(await this.client.call("plan.finish", { conversation: id }));
  }

  /**
   * The human gives the bot a goal; `objective` is also their first message.
   * `planVersion`: the goal carries out that proposed plan, which the server approves with the start.
   */
  async startGoal(
    id: number,
    objective: string,
    limits: { max_turns: number; cap_usd?: number; max_minutes?: number },
    planVersion?: number,
    attachments: string[] = [],
  ) {
    const files = attachments.length ? { attachments } : {};
    const plan = planVersion === undefined ? {} : { plan_version: planVersion };
    this.replace(await this.client.call("goal.start", { conversation: id, objective, ...limits, ...plan, ...files }));
  }

  async stopGoal(id: number) {
    this.replace(await this.client.call("goal.stop", { conversation: id }));
  }

  /** After a pause, a stop or a report: by the human's hand, never automatic. */
  async resumeGoal(id: number) {
    this.replace(await this.client.call("goal.resume", { conversation: id }));
  }

  /** The human confirms the goal the bot reported on. */
  async closeGoal(id: number) {
    this.replace(await this.client.call("goal.close", { conversation: id }));
  }

  /**
   * The human reads the conversation: it is no longer unread, on any device.
   * Silent when the server is older or the call fails: the dot only stays.
   */
  async markRead(id: number) {
    if (!this.client.can("conversation.read")) return;
    try {
      this.replace(await this.client.call("conversation.read", { conversation: id }));
    } catch {
      // A deleted conversation, or a connection that went away.
    }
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
    for (const a of activities) this.set(a.conversation, a.state, a.awaiting_answer, a.goal);
  }

  private set(id: number, state: ConversationState, awaiting?: boolean, goal?: GoalPhase) {
    this.states[id] = state;
    this.markAwaiting(id, awaiting);
    this.markGoal(id, goal);
    // The details of a request only come with the conversation's events.
    if (state === "permission") this.chats.open(id);
  }

  /** Questions wait or not: the list shows it before the next refresh. */
  private markAwaiting(id: number, awaiting = false) {
    const c = this.get(id);
    if (!c || !!c.awaiting_answer === awaiting) return;
    const next = { ...c, awaiting_answer: awaiting };
    this.list = this.list.map((l) => (l.id === id ? next : l));
    const view = this.chats.views[id];
    if (view?.conversation) view.conversation = { ...view.conversation, awaiting_answer: awaiting };
  }

  /** Where the goal stands, ahead of the next refresh of the list. */
  private markGoal(id: number, phase?: GoalPhase) {
    const c = this.get(id);
    if (!c?.goal_state || !phase || c.goal_state.phase === phase) return;
    const next = { ...c, goal_state: { ...c.goal_state, phase } };
    this.list = this.list.map((l) => (l.id === id ? next : l));
    const view = this.chats.views[id];
    if (view?.conversation?.goal_state) {
      view.conversation = { ...view.conversation, goal_state: { ...view.conversation.goal_state, phase } };
    }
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
      this.set(n.params.conversation, n.params.state, n.params.awaiting_answer, n.params.goal);
      if (n.params.state === "idle" || !this.get(n.params.conversation)) this.soon();
    } else if (n.method === "conversation_updated") {
      // Another device read it, or a turn ended: only a conversation we know is replaced.
      if (this.get(n.params.conversation.id)) this.replace(n.params.conversation);
      else this.soon();
    } else if (n.method === "closed") {
      this.soon();
    } else if (n.method === "event") {
      const type = n.params.type;
      // The mode itself may have changed with the plan (approved from another device).
      if (type === "plan") void this.mirror(n.params.conversation);
      if (["user_message", "message_end", "cancelled", "error", "goal"].includes(type)) this.soon();
    }
  }
}
