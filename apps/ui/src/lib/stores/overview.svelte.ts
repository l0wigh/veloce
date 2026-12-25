// What each open conversation is doing, in short: the data of the overview page.
import type { Pulse } from "../proto/Pulse";
import type { TaskInfo } from "../proto/TaskInfo";
import type { RpcClient } from "../rpc/client";
import type { Pending } from "./chats.svelte";

/** Sorted, oldest turn first: the cards keep their place while others come and go. */
const byStart = (a: Pulse, b: Pulse) =>
  (a.turn_started_at ?? 0) - (b.turn_started_at ?? 0) || a.conversation - b.conversation;

export class OverviewStore {
  /** The last pulse of every conversation the server has open. */
  pulses = $state.raw(new Map<number, Pulse>());
  loaded = $state(false);

  private all = $derived([...this.pulses.values()]);
  /** Something waits for the human. */
  waiting = $derived(this.all.filter(waits).sort(byStart));
  /** Working, or blocked on a permission. */
  active = $derived(this.all.filter(works).sort(byStart));
  /** Nothing runs and nothing is asked. */
  resting = $derived(this.all.filter((p) => !works(p) && !waits(p)).sort(byStart));
  /** Every durable ticket of every open conversation, the oldest first. */
  tasks = $derived(
    this.all
      .flatMap((p) => (p.tasks ?? []).map((t) => ({ ...t, conversation: p.conversation })))
      .sort((a, b) => a.created - b.created || a.id - b.id),
  );

  /** Permissions asked by bots in the background once their turn is over: no event tells them. */
  asked = $derived(
    this.all.flatMap((p): Pending[] =>
      p.permission?.bot
        ? [
            {
              conversation: p.conversation,
              callId: p.permission.call_id,
              bot: p.permission.bot,
              name: p.permission.summary.split(" ")[0],
              args: p.permission.arguments ?? null,
              summary: p.permission.summary,
              reason: p.permission.reason,
              expiresAt: p.permission.expires_at,
              waiting: true,
            },
          ]
        : [],
    ),
  );

  constructor(private readonly client: RpcClient) {
    client.onNotification((n) => {
      if (n.method === "pulse") this.set(n.params);
      else if (n.method === "conversations_deleted") this.drop(n.params.conversations);
    });
    client.onReady(() => void this.sync());
  }

  get(conversation: number): Pulse | undefined {
    return this.pulses.get(conversation);
  }

  clear() {
    this.pulses = new Map();
    this.loaded = false;
  }

  stopTask(conversation: number, id: number) {
    return this.client.call("task.stop", { conversation, id });
  }

  restartTask(conversation: number, id: number) {
    return this.client.call("task.restart", { conversation, id });
  }

  private set(pulse: Pulse) {
    const next = new Map(this.pulses);
    next.set(pulse.conversation, pulse);
    this.pulses = next;
  }

  private drop(conversations: number[]) {
    const next = new Map(this.pulses);
    for (const id of conversations) next.delete(id);
    this.pulses = next;
  }

  /** The snapshot replaces everything: what is missing from it is closed. */
  private async sync() {
    if (!this.client.can("overview.subscribe")) {
      this.clear();
      return;
    }
    const pulses = await this.client.call("overview.subscribe").catch(() => null);
    if (!pulses) return;
    this.pulses = new Map(pulses.map((p) => [p.conversation, p]));
    this.loaded = true;
  }
}

/** The bot works, waits for a permission, or has a bot working for it in the background. */
export function works(p: Pulse): boolean {
  return p.state === "running" || p.state === "permission" || (p.calls?.length ?? 0) > 0;
}

/** Something is asked of the human. */
export function waits(p: Pulse): boolean {
  return (
    !!p.permission ||
    !!p.awaiting_answer ||
    p.plan === "proposed" ||
    p.plan === "reported" ||
    p.goal === "reported" ||
    p.goal === "paused"
  );
}
