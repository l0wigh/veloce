// The open conversations: history, live events, and what can be done in them.
import { untrack } from "svelte";
import type { Conversation } from "../proto/Conversation";
import type { Effort } from "../proto/Effort";
import type { Event } from "../proto/Event";
import type { RpcClient } from "../rpc/client";
import type { Notification } from "../rpc/methods";
import {
  answered,
  apply,
  carryOver,
  empty,
  fromHistory,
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
  error: string | null;
}

export type Pending = PendingPermission & { conversation: number };

export class ChatStore {
  views = $state<Record<number, ChatView>>({});
  /** Events received while `conversation.open` is in flight. */
  private buffers = new Map<number, Event[]>();

  constructor(private readonly client: RpcClient) {
    client.onNotification((n) => this.hear(n));
    client.onReady(() => {
      this.buffers.clear();
      for (const view of Object.values(this.views)) void this.load(view.id);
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
          error: null,
        };
        void this.load(id);
      }
      return this.views[id];
    });
  }

  forget(id: number) {
    delete this.views[id];
    this.buffers.delete(id);
  }

  clear() {
    this.views = {};
    this.buffers.clear();
  }

  async load(id: number) {
    const buffer: Event[] = [];
    this.buffers.set(id, buffer);
    try {
      const opened = await this.client.call("conversation.open", { conversation: id });
      const previous = this.views[id];
      // Forgotten, or a newer load has taken over.
      if (!previous || this.buffers.get(id) !== buffer) return;
      const fresh = fromHistory(opened.conversation.bot, opened.history);
      const state = opened.conversation.state;
      if (previous.running && state !== "idle") carryOver(previous, fresh);
      else fresh.running = state === "running" || state === "permission";
      this.views[id] = {
        ...fresh,
        id,
        conversation: opened.conversation,
        summary: opened.summary,
        loading: false,
        error: null,
      };
      this.buffers.delete(id);
      buffer.forEach((e) => apply(this.views[id], e));
    } catch (e) {
      if (this.buffers.get(id) !== buffer) return;
      this.buffers.delete(id);
      const view = this.views[id];
      // A lost connection is not the conversation's fault: the next one reloads.
      if (view && this.client.status === "open") {
        view.loading = false;
        view.error = (e as Error).message;
      }
    }
  }

  /** The message appears through the `user_message` event. */
  async send(id: number, text: string, reasoning?: Effort, attachments?: string[]) {
    await this.client.call("message.send", { conversation: id, text, reasoning, attachments });
  }

  async cancel(id: number) {
    await this.client.call("turn.cancel", { conversation: id });
  }

  undo(id: number) {
    return this.client.call("turn.undo", { conversation: id });
  }

  /** `false`: the request was no longer waiting. */
  async answer(id: number, callId: string, allow: boolean) {
    const matched = await this.client.call("permission.answer", {
      conversation: id,
      call_id: callId,
      allow,
    });
    if (this.views[id]) answered(this.views[id], callId);
    return matched;
  }

  private hear(n: Notification) {
    if (n.method === "event") {
      const { conversation: id, ...event } = n.params;
      const buffer = this.buffers.get(id);
      if (buffer) buffer.push(event as Event);
      else if (this.views[id]) apply(this.views[id], event as Event);
    } else if (n.method === "lagged" || n.method === "closed") {
      // Reopen; a deleted conversation then ends with an error.
      if (this.views[n.params.conversation]) void this.load(n.params.conversation);
    } else if (n.method === "conversations_deleted") {
      // It may have been reopened before its data was gone.
      for (const id of n.params.conversations) if (this.views[id]) void this.load(id);
    }
  }
}
