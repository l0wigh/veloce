// The open conversations: history, live events, and what can be done in them.
import { untrack } from "svelte";
import type { TaskInfo } from "../proto/TaskInfo";
import type { Conversation } from "../proto/Conversation";
import type { Effort } from "../proto/Effort";
import type { Event } from "../proto/Event";
import type { Reply } from "../proto/Reply";
import type { RpcClient } from "../rpc/client";
import type { Notification } from "../rpc/methods";
import {
  answered,
  apply,
  empty,
  fromHistory,
  follow,
  pendingPermissions,
  type PendingPermission,
  type Transcript,
} from "./transcript";

export interface ChatView extends Transcript {
  id: number;
  conversation: Conversation | null;
  /** Summary of the older messages, after a compaction. */
  summary: string | null;
  loading: boolean;
  /** Changes each time the view is made anew from the history; 0 before. */
  loaded: number;
  error: string | null;
}

export type Pending = PendingPermission & { conversation: number };

export class ChatStore {
  views = $state<Record<number, ChatView>>({});
  /** Conversations whose `conversation.open` is not answered yet. */
  private loading = new Set<number>();
  private loads = 0;

  constructor(private readonly client: RpcClient) {
    client.onNotification((n) => this.hear(n));
    client.onReady(() => {
      this.loading.clear();
      // One may have been deleted meanwhile.
      for (const view of Object.values(this.views)) void this.reopen(view.id);
    });
  }

  /** Every request waiting for the user, over all open conversations. */
  get pending(): Pending[] {
    return Object.values(this.views).flatMap((v) =>
      pendingPermissions(v).map((p) => ({ ...p, conversation: v.id })),
    );
  }

  /**
   * Opens once; events then keep the view up to date. Call it from an `$effect`
   * (or an event), then read `views[id]`; calling again retries after an error.
   */
  open(id: number): ChatView {
    // Untracked: the calling effect must not run again when the view changes.
    return untrack(() => {
      if (!this.views[id] || this.views[id].error) {
        this.views[id] = {
          ...empty(),
          id,
          conversation: null,
          summary: null,
          loading: true,
          loaded: 0,
          error: null,
        };
        void this.load(id);
      }
      return this.views[id];
    });
  }

  /** Brings the background calls of a conversation up to date with its tickets. */
  follow(id: number, tasks: TaskInfo[]) {
    const view = this.views[id];
    if (view && !view.loading) follow(view, tasks);
  }

  forget(id: number) {
    delete this.views[id];
    this.loading.delete(id);
  }

  clear() {
    this.views = {};
    this.loading.clear();
  }

  /**
   * The history, then what the server replays of the running turn as events.
   * Those received before the answer are dropped: both already hold them.
   * Every answer starts the view over, even if another request follows: its
   * replay comes after it, and the server answers in order.
   */
  async load(id: number) {
    this.loading.add(id);
    try {
      const opened = await this.client.call("conversation.open", { conversation: id });
      // Forgotten meanwhile.
      if (!this.views[id]) return;
      const fresh = fromHistory(
        opened.conversation.bot,
        opened.history,
        opened.traces,
        opened.notes,
        opened.questions,
      );
      const state = opened.conversation.state;
      fresh.started = Object.fromEntries((opened.running ?? []).map((r) => [r.call_id, r.started_ms]));
      fresh.running = state === "running" || state === "permission";
      this.views[id] = {
        ...fresh,
        id,
        conversation: opened.conversation,
        summary: opened.summary,
        loading: false,
        loaded: ++this.loads,
        error: null,
      };
      this.loading.delete(id);
    } catch (e) {
      this.loading.delete(id);
      const view = this.views[id];
      // A lost connection is not the conversation's fault: the next one reloads.
      if (view && this.client.status === "open") {
        view.loading = false;
        view.error = (e as Error).message;
      }
    }
  }

  /** After a close: a deleted conversation ends with an error, and asks nothing more. */
  private async reopen(id: number) {
    if (!this.views[id]) return;
    await this.load(id);
    const view = this.views[id];
    if (view?.error) for (const p of pendingPermissions(view)) answered(view, p.callId);
  }

  /** The message appears through the `user_message` event. */
  async send(id: number, text: string, reasoning?: Effort, attachments?: string[]) {
    await this.client.call("message.send", { conversation: id, text, reasoning, attachments });
  }

  /** The same for what was said out loud, during a call. */
  async say(id: number, text: string, attachments?: string[]) {
    await this.client.call("message.send", { conversation: id, text, attachments, spoken: true });
  }

  /** The replies appear through the `user_message` event, as a message does. */
  async reply(id: number, callId: string, replies: Reply[]) {
    await this.client.call("question.answer", { conversation: id, id: callId, replies });
  }

  async cancel(id: number) {
    await this.client.call("turn.cancel", { conversation: id });
  }

  undo(id: number) {
    return this.client.call("turn.undo", { conversation: id });
  }

  /**
   * `false`: the request was no longer waiting. `always`: allowing also writes
   * a rule, for a tool of an MCP server; the request stays pending if it fails.
   */
  async answer(id: number, callId: string, allow: boolean, always = false) {
    const matched = await this.client.call("permission.answer", {
      conversation: id,
      call_id: callId,
      allow,
      ...(always ? { always } : {}),
    });
    if (this.views[id]) answered(this.views[id], callId);
    return matched;
  }

  private hear(n: Notification) {
    if (n.method === "event") {
      const { conversation: id, ...event } = n.params;
      const view = this.views[id];
      if (this.loading.has(id) || !view) return;
      // The plan is the conversation's, not a turn's.
      if (event.type === "plan" && view.conversation) {
        view.conversation = { ...view.conversation, plan_state: event.plan ?? undefined };
      } else if (event.type === "goal" && view.conversation) {
        // Likewise the goal.
        view.conversation = { ...view.conversation, goal_state: event.goal ?? undefined };
      } else apply(view, event as Event);
    } else if (n.method === "lagged") {
      if (this.views[n.params.conversation]) void this.load(n.params.conversation);
    } else if (n.method === "closed") {
      void this.reopen(n.params.conversation);
    } else if (n.method === "conversations_deleted") {
      // It may have been reopened before its data was gone.
      for (const id of n.params.conversations) void this.reopen(id);
    }
  }
}
