import { describe, expect, it, vi } from "vitest";
import { BotStore } from "./bots.svelte";
import { ChatStore } from "./chats.svelte";
import { ConversationStore } from "./conversations.svelte";
import { fakeClient, settle } from "./fake";
import { SessionStore } from "./session.svelte";
import type { Turn } from "./transcript";

const conversation = { id: 4, bot: "coder", folder: null, title: "T" };
const opened = { conversation, summary: null, history: [] };
const delta = { conversation: 4, type: "delta", id: 1, text: "a" };
const asked = {
  conversation: 4,
  type: "permission_asked",
  id: 1,
  call_id: "a",
  summary: "run ls",
  reason: "r",
};

function setup() {
  const fake = fakeClient();
  const chats = new ChatStore(fake.client);
  const conversations = new ConversationStore(fake.client, chats);
  fake.client.start();
  fake.socket().accept(["activity.subscribe"]);
  return { ...fake, chats, conversations };
}

describe("ChatStore", () => {
  it("asks nothing more for a conversation that was deleted", async () => {
    const { chats, socket } = setup();
    chats.open(4);
    socket().reply("conversation.open", opened);
    await settle();
    socket().notify("event", {
      conversation: 4,
      type: "tool_call_requested",
      id: 1,
      call: { id: "a", name: "shell", arguments: {} },
    });
    socket().notify("event", asked);
    expect(chats.pending).toHaveLength(1);
    socket().notify("conversations_deleted", { conversations: [4] });
    socket().fail("conversation.open", "no such conversation");
    await settle();
    expect(chats.views[4].error).toBeTruthy();
    expect(chats.pending).toEqual([]);
  });

  it("asks nothing more for a conversation deleted while disconnected", async () => {
    const { chats, client, socket } = setup();
    chats.open(4);
    socket().reply("conversation.open", opened);
    await settle();
    socket().notify("event", {
      conversation: 4,
      type: "tool_call_requested",
      id: 1,
      call: { id: "a", name: "shell", arguments: {} },
    });
    socket().notify("event", asked);
    expect(chats.pending).toHaveLength(1);
    socket().drop();
    client.wake();
    socket().accept();
    socket().fail("conversation.open", "no such conversation");
    await settle();
    expect(chats.views[4].error).toBeTruthy();
    expect(chats.pending).toEqual([]);
    client.stop();
  });

  it("drops what came before the answer, and applies what follows it", async () => {
    const { chats, socket } = setup();
    chats.open(4);
    socket().notify("event", delta);
    socket().reply("conversation.open", opened);
    await settle();
    socket().notify("event", delta);
    socket().notify("event", delta);
    expect(chats.views[4].loading).toBe(false);
    expect((chats.views[4].items[0] as Turn).blocks).toEqual([{ kind: "text", text: "aa" }]);
  });

  it("keeps the plan in the conversation, not in a turn", async () => {
    const { chats, socket } = setup();
    chats.open(4);
    socket().reply("conversation.open", opened);
    await settle();
    const state = { path: "/p/.veloce/plans/a.md", version: 2, phase: "proposed" };
    socket().notify("event", { conversation: 4, type: "plan", plan: state });
    expect(chats.views[4].conversation?.plan_state).toEqual(state);
    expect(chats.views[4].items).toEqual([]);
    socket().notify("event", { conversation: 4, type: "plan", plan: null });
    expect(chats.views[4].conversation?.plan_state).toBeUndefined();
    expect(chats.views[4].items).toEqual([]);
  });

  it("keeps the goal in the conversation too, and draws the nudge in the thread", async () => {
    const { chats, socket } = setup();
    chats.open(4);
    socket().reply("conversation.open", opened);
    await settle();
    const goal = { objective: "o", phase: "running", turn: 2, max_turns: 20, spent_microusd: 0 };
    socket().notify("event", { conversation: 4, type: "goal", goal });
    expect(chats.views[4].conversation?.goal_state).toEqual(goal);
    expect(chats.views[4].items).toEqual([]);
    socket().notify("event", {
      conversation: 4,
      type: "nudged",
      nudge: { turn: 2, max_turns: 20, text: "t" },
    });
    expect(chats.views[4].items.map((i) => i.kind)).toEqual(["nudge"]);
    socket().notify("event", { conversation: 4, type: "goal", goal: null });
    expect(chats.views[4].conversation?.goal_state).toBeUndefined();
  });

  it("reopens after lagged and after a reconnection", async () => {
    const { chats, client, socket } = setup();
    chats.open(4);
    socket().reply("conversation.open", opened);
    await settle();
    socket().notify("lagged", { conversation: 4 });
    socket().reply("conversation.open", opened);
    await settle();
    socket().drop();
    client.wake();
    socket().accept();
    socket().reply("conversation.open", { ...opened, summary: "s" });
    await settle();
    expect(chats.views[4].summary).toBe("s");
    client.stop();
  });

  it("shows the running turn once, however often it is opened", async () => {
    const { chats, client, socket } = setup();
    const running = { ...opened, conversation: { ...conversation, state: "running" } };
    const replay = [
      { conversation: 4, type: "user_message", text: "go" },
      { conversation: 4, type: "message_start", id: 1, bot: "coder" },
      delta,
    ];
    const answer = async () => {
      socket().reply("conversation.open", running);
      await settle();
      replay.forEach((e) => socket().notify("event", e));
    };
    const shown = () => chats.views[4].items.map(({ key: _, ...item }) => item);
    chats.open(4);
    await answer();
    const first = shown();
    expect(first).toHaveLength(2);
    // Too slow: what the old relay still had on the way is in the replay.
    socket().notify("lagged", { conversation: 4 });
    socket().notify("event", delta);
    await answer();
    expect(shown()).toEqual(first);
    socket().drop();
    client.wake();
    socket().accept();
    await answer();
    expect(shown()).toEqual(first);
    expect(chats.views[4].running).toBe(true);
    client.stop();
  });

  it("shows the replay once when two requests are answered in turn", async () => {
    const fake = fakeClient();
    const chats = new ChatStore(fake.client);
    fake.client.start();
    // Asked before the connection: sent along with the one made once it is up.
    chats.open(4);
    fake.socket().accept();
    for (let i = 0; i < 2; i++) {
      fake.socket().reply("conversation.open", opened);
      await settle();
      fake.socket().notify("event", delta);
    }
    expect((chats.views[4].items[0] as Turn).blocks).toEqual([{ kind: "text", text: "a" }]);
    fake.client.stop();
  });

  it("answers a permission request", async () => {
    const { chats, socket } = setup();
    chats.open(4);
    socket().reply("conversation.open", opened);
    await settle();
    socket().notify("event", asked);
    expect(chats.pending).toMatchObject([{ conversation: 4, callId: "a" }]);
    const answer = chats.answer(4, "a", true);
    expect(socket().sent.at(-1)?.params).toEqual({ conversation: 4, call_id: "a", allow: true });
    socket().reply("permission.answer", true);
    await expect(answer).resolves.toBe(true);
    expect(chats.pending).toEqual([]);
  });

  it("asks to allow a tool for good only when told so", async () => {
    const { chats, socket } = setup();
    chats.open(4);
    socket().reply("conversation.open", opened);
    await settle();
    socket().notify("event", asked);
    const answer = chats.answer(4, "a", true, true);
    expect(socket().sent.at(-1)?.params).toEqual({
      conversation: 4,
      call_id: "a",
      allow: true,
      always: true,
    });
    socket().reply("permission.answer", true);
    await expect(answer).resolves.toBe(true);
  });

  it("says why a conversation cannot be opened", async () => {
    const { chats, socket } = setup();
    chats.open(9);
    socket().fail("conversation.open", "conversation 9 not found");
    await settle();
    expect(chats.views[9]).toMatchObject({ loading: false, error: "conversation 9 not found" });
  });
});

describe("ConversationStore", () => {
  it("opens the conversations that wait for an answer", async () => {
    const { chats, conversations, socket } = setup();
    socket().reply("conversation.list", [conversation]);
    await settle();
    socket().reply("activity.subscribe", [{ conversation: 4, state: "permission" }]);
    await settle();
    expect(conversations.state(4)).toBe("permission");
    expect(chats.views[4]).toBeDefined();
  });
});

describe("ConversationStore, questions that wait", () => {
  it("follows the activity: set when the turn ends, cleared when a message leaves", async () => {
    const { chats, conversations, socket } = setup();
    socket().reply("conversation.list", [conversation]);
    await settle();
    socket().reply("activity.subscribe", []);
    await settle();
    expect(conversations.get(4)?.awaiting_answer).toBeFalsy();

    chats.open(4);
    socket().reply("conversation.open", opened);
    await settle();
    socket().notify("activity", { conversation: 4, state: "idle", awaiting_answer: true });
    expect(conversations.get(4)?.awaiting_answer).toBe(true);
    // The open view reads the same flag.
    expect(chats.views[4].conversation?.awaiting_answer).toBe(true);

    socket().notify("activity", { conversation: 4, state: "running" });
    expect(conversations.get(4)?.awaiting_answer).toBe(false);
    expect(chats.views[4].conversation?.awaiting_answer).toBe(false);
  });

  it("reads it from the activity of a conversation open on the server", async () => {
    const { conversations, socket } = setup();
    socket().reply("conversation.list", [{ ...conversation, awaiting_answer: false }]);
    await settle();
    socket().reply("activity.subscribe", [{ conversation: 4, state: "idle", awaiting_answer: true }]);
    await settle();
    expect(conversations.get(4)?.awaiting_answer).toBe(true);
  });
});

describe("SessionStore", () => {
  it("goes back to pairing once the device is revoked", async () => {
    const { client, socket } = fakeClient();
    let device: unknown = { id: 1, name: "n" };
    const signedOut = vi.fn();
    const api = { getSession: async () => device as never, pair: vi.fn() };
    const session = new SessionStore(client, api, signedOut);
    new BotStore(client);
    await session.start();
    expect(session.auth).toBe("paired");
    socket().accept(["bot.list"]);
    expect(session.can("bot.list")).toBe(true);
    device = null;
    socket().drop();
    await settle();
    expect(session.auth).toBe("anonymous");
    expect(client.status).toBe("stopped");
    expect(signedOut).toHaveBeenCalled();
  });
});
