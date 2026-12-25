import { describe, expect, it } from "vitest";
import type { Conversation } from "../proto/Conversation";
import type { Pulse } from "../proto/Pulse";
import type { TaskInfo } from "../proto/TaskInfo";
import { ChatStore } from "./chats.svelte";
import { ConversationStore } from "./conversations.svelte";
import { fakeClient, settle } from "./fake";
import { OverviewStore } from "./overview.svelte";

const pulse = (conversation: number, more: Partial<Pulse> = {}): Pulse => ({
  conversation,
  bot: "coder",
  state: "idle",
  ...more,
});
const conv = (id: number, more: Partial<Conversation> = {}): Conversation => ({
  id,
  bot: "coder",
  folder: null,
  title: `T${id}`,
  ...more,
});
const task = (id: number, more: Partial<TaskInfo> = {}): TaskInfo => ({
  id,
  conversation: 1,
  caller: "coder",
  target: "writer",
  kind: "ask",
  state: "running",
  created: 1_000,
  ...more,
});

function setup(capabilities = ["activity.subscribe", "overview.subscribe", "conversation.read"]) {
  const fake = fakeClient();
  const chats = new ChatStore(fake.client);
  const conversations = new ConversationStore(fake.client, chats);
  const overview = new OverviewStore(fake.client);
  fake.client.start();
  fake.socket().accept(capabilities);
  return { ...fake, chats, conversations, overview };
}

describe("OverviewStore", () => {
  it("lists what a bot in the background asks once its turn is over", async () => {
    const { overview, socket } = setup();
    const permission = { call_id: "c", summary: "write a.txt", reason: "r", expires_at: 9 };
    socket().reply("overview.subscribe", [
      pulse(1, { permission: { ...permission, bot: "writer", arguments: { path: "a.txt" } } }),
      // Of the turn under way: the events of the conversation tell it.
      pulse(2, { state: "permission", permission }),
    ]);
    await settle();
    expect(overview.asked).toMatchObject([
      { conversation: 1, callId: "c", bot: "writer", name: "write", args: { path: "a.txt" } },
    ]);
  });

  it("forgets the conversations that are deleted", async () => {
    const { overview, socket } = setup();
    socket().reply("overview.subscribe", [pulse(1, { awaiting_answer: true }), pulse(2)]);
    await settle();
    expect(overview.waiting).toHaveLength(1);
    socket().notify("conversations_deleted", { conversations: [1] });
    expect(overview.waiting).toEqual([]);
    expect(overview.get(2)).toBeTruthy();
  });

  it("takes the snapshot, then the pulses", async () => {
    const { overview, socket } = setup();
    expect(overview.loaded).toBe(false);
    socket().reply("overview.subscribe", [pulse(1, { state: "running", turn_started_at: 5 })]);
    await settle();
    expect(overview.loaded).toBe(true);
    expect(overview.get(1)?.state).toBe("running");
    socket().notify("pulse", pulse(1, { state: "idle" }));
    socket().notify("pulse", pulse(2, { state: "running", turn_started_at: 9 }));
    expect(overview.get(1)?.state).toBe("idle");
    expect([...overview.pulses.keys()]).toEqual([1, 2]);
  });

  it("sorts what waits, what works and what rests", async () => {
    const { overview, socket } = setup();
    socket().reply("overview.subscribe", [
      pulse(1, { state: "running", turn_started_at: 20 }),
      pulse(2, { state: "permission", turn_started_at: 10, permission: { call_id: "a", summary: "s", reason: "r" } }),
      pulse(3),
      pulse(7, { calls: [{ bot: "b", background: true, started_at: 1 }] }),
      pulse(4, { awaiting_answer: true }),
      pulse(5, { plan: "approved" }),
      pulse(6, { goal: "paused" }),
    ]);
    await settle();
    // Oldest turn first: the cards keep their place.
    expect(overview.active.map((p) => p.conversation)).toEqual([7, 2, 1]);
    // Idle ones have no start: they come first, by number.
    expect(overview.waiting.map((p) => p.conversation)).toEqual([4, 6, 2]);
    expect(overview.resting.map((p) => p.conversation)).toEqual([3, 5]);
  });

  it("subscribes again after a reconnection, and forgets what was closed meanwhile", async () => {
    const { overview, client, socket } = setup();
    socket().reply("overview.subscribe", [pulse(1, { state: "running" }), pulse(2)]);
    await settle();
    socket().drop();
    client.wake();
    socket().accept(["activity.subscribe", "overview.subscribe"]);
    socket().reply("overview.subscribe", [pulse(2, { state: "running" })]);
    await settle();
    expect([...overview.pulses.keys()]).toEqual([2]);
    expect(overview.get(2)?.state).toBe("running");
    client.stop();
  });

  it("stays empty with a server that does not know the overview", async () => {
    const { overview, socket } = setup(["activity.subscribe"]);
    await settle();
    expect(socket().sent.some((r) => r.method === "overview.subscribe")).toBe(false);
    expect(overview.loaded).toBe(false);
    expect(overview.pulses.size).toBe(0);
  });

  it("clear() empties it", async () => {
    const { overview, socket } = setup();
    socket().reply("overview.subscribe", [pulse(1)]);
    await settle();
    overview.clear();
    expect(overview.pulses.size).toBe(0);
    expect(overview.loaded).toBe(false);
  });

  it("collects the durable tickets of every conversation, oldest first", async () => {
    const { overview, socket } = setup();
    socket().reply("overview.subscribe", [
      pulse(1, { tasks: [task(3, { created: 3_000 }), task(1, { created: 1_000 })] }),
      pulse(2, { tasks: [task(2, { created: 2_000, conversation: 2 })] }),
      pulse(3),
    ]);
    await settle();
    expect(overview.tasks.map((t) => t.id)).toEqual([1, 2, 3]);
    expect(overview.tasks[1].conversation).toBe(2);
  });

  it("sees a ticket change when the pulse is republished", async () => {
    const { overview, socket } = setup();
    socket().reply("overview.subscribe", [pulse(1, { tasks: [task(1)] })]);
    await settle();
    expect(overview.tasks[0].state).toBe("running");
    socket().notify("pulse", pulse(1, { tasks: [task(1, { state: "done", ended: 5_000 })] }));
    expect(overview.tasks[0].state).toBe("done");
  });

  it("stops a ticket through task.stop", async () => {
    const { overview, socket } = setup();
    socket().reply("overview.subscribe", [pulse(1, { tasks: [task(1)] })]);
    await settle();
    const done = overview.stopTask(1, 1);
    expect(socket().sent.find((r) => r.method === "task.stop")?.params).toEqual({ conversation: 1, id: 1 });
    socket().reply("task.stop", task(1, { state: "stopped", ended: 5_000 }));
    await done;
  });

  it("restarts a ticket through task.restart", async () => {
    const { overview, socket } = setup();
    socket().reply("overview.subscribe", [pulse(1, { tasks: [task(1, { state: "done", ended: 5_000 })] })]);
    await settle();
    const done = overview.restartTask(1, 1);
    expect(socket().sent.find((r) => r.method === "task.restart")?.params).toEqual({ conversation: 1, id: 1 });
    socket().reply("task.restart", task(1, { state: "running", ended: undefined }));
    await done;
  });
});

describe("unread conversations", () => {
  async function listed(list: Conversation[]) {
    const s = setup();
    s.socket().reply("conversation.list", list);
    await settle();
    return s;
  }

  it("replaces the conversation on conversation_updated", async () => {
    const { conversations, socket } = await listed([conv(1), conv(2, { unread: true })]);
    socket().notify("conversation_updated", { conversation: conv(1, { unread: true }) });
    expect(conversations.get(1)?.unread).toBe(true);
    socket().notify("conversation_updated", { conversation: conv(2) });
    expect(conversations.get(2)?.unread).toBeUndefined();
    expect(conversations.list.map((c) => c.id)).toEqual([1, 2]);
  });

  it("updates the open chat too", async () => {
    const { chats, conversations, socket } = await listed([conv(1)]);
    chats.open(1);
    socket().reply("conversation.open", { conversation: conv(1), summary: null, history: [] });
    await settle();
    socket().notify("conversation_updated", { conversation: conv(1, { unread: true }) });
    expect(chats.views[1].conversation?.unread).toBe(true);
    expect(conversations.get(1)?.unread).toBe(true);
  });

  it("asks the list again for a conversation it does not know", async () => {
    const { conversations, socket } = await listed([conv(1)]);
    socket().notify("conversation_updated", { conversation: conv(7, { unread: true }) });
    expect(conversations.get(7)).toBeUndefined();
    await new Promise((r) => setTimeout(r, 350));
    socket().reply("conversation.list", [conv(7, { unread: true }), conv(1)]);
    await settle();
    expect(conversations.get(7)?.unread).toBe(true);
  });

  it("calls conversation.read and keeps the answer", async () => {
    const { conversations, socket } = await listed([conv(1, { unread: true })]);
    const done = conversations.markRead(1);
    expect(socket().sent.find((r) => r.method === "conversation.read")?.params).toEqual({
      conversation: 1,
    });
    socket().reply("conversation.read", conv(1));
    await done;
    expect(conversations.get(1)?.unread).toBeUndefined();
  });

  it("does nothing against an older server, and swallows a failure", async () => {
    const old = setup(["activity.subscribe"]);
    old.socket().reply("conversation.list", [conv(1, { unread: true })]);
    await settle();
    await old.conversations.markRead(1);
    expect(old.socket().sent.some((r) => r.method === "conversation.read")).toBe(false);

    const { conversations, socket } = await listed([conv(1, { unread: true })]);
    const done = conversations.markRead(1);
    socket().fail("conversation.read", "no such conversation");
    await done;
    expect(conversations.get(1)?.unread).toBe(true);
  });
});
