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
  it("replays the events received while opening", async () => {
    const { chats, socket } = setup();
    chats.open(4);
    socket().notify("event", delta);
    socket().reply("conversation.open", opened);
    await settle();
    socket().notify("event", delta);
    expect(chats.views[4].loading).toBe(false);
    expect((chats.views[4].items[0] as Turn).blocks).toEqual([{ kind: "text", text: "aa" }]);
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
