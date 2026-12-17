import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Attachment } from "../proto/Attachment";
import { ChatStore } from "./chats.svelte";
import { ConversationStore } from "./conversations.svelte";
import { HeicError } from "../files/shrink";
import { DraftStore } from "./drafts.svelte";
import { fakeClient, settle } from "./fake";

/** The uploads started, to be finished by hand. */
const uploads = vi.hoisted(() => [] as { done: (a: Attachment) => void; aborted: boolean }[]);
const shrink = vi.hoisted(() => vi.fn());
vi.mock("../files/shrink", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../files/shrink")>()),
  shrink,
}));
vi.mock("../files/upload", () => ({
  MAX_FILES: 20,
  MAX_SIZE: 1000,
  upload: () => {
    const sent = { aborted: false } as (typeof uploads)[number];
    const done = new Promise<Attachment>((resolve) => (sent.done = resolve));
    uploads.push(sent);
    return { done, abort: () => (sent.aborted = true) };
  },
}));

const uploaded = { id: "a".repeat(64), name: "a.txt", media_type: "text/plain", size: 1 };
const conversation = (id: number) => ({ id, bot: "coder", folder: null, title: "T" });

async function setup() {
  const fake = fakeClient();
  const drafts = new DraftStore();
  const chats = new ChatStore(fake.client);
  const conversations = new ConversationStore(fake.client, chats, (id) => drafts.discard(id));
  fake.client.start();
  fake.socket().accept();
  fake.socket().reply("conversation.list", [conversation(4), conversation(5)]);
  await settle();
  for (const id of [4, 5]) {
    drafts.setText(id, "unsent");
    drafts.add(id, [new File(["x"], "a.txt")]);
  }
  await settle();
  return { ...fake, drafts, conversations };
}

/** Conversation 4 lost its draft, its upload stopped; 5 kept both. */
async function expectDiscarded(drafts: DraftStore) {
  expect(uploads.map((u) => u.aborted)).toEqual([true, false]);
  // An upload that ends all the same brings nothing back.
  uploads[0].done(uploaded);
  await settle();
  expect([drafts.text(4), drafts.of(4)]).toEqual(["", []]);
  expect(drafts.files[4]).toBeUndefined();
  expect([drafts.text(5), drafts.of(5).length]).toEqual(["unsent", 1]);
}

beforeEach(() => {
  uploads.length = 0;
  shrink.mockReset().mockImplementation(async (file: File) => file);
});

describe("the draft of a deleted conversation", () => {
  it("is dropped when deleted from this window", async () => {
    const { drafts, conversations, socket } = await setup();
    const removed = conversations.remove(4);
    socket().reply("conversation.delete", null);
    await removed;
    await expectDiscarded(drafts);
  });

  it("is dropped when the server says so: another window, or a bot with its data", async () => {
    const { drafts, socket } = await setup();
    socket().notify("conversations_deleted", { conversations: [4] });
    await expectDiscarded(drafts);
  });

  it("is dropped when the conversation left the list unannounced", async () => {
    const { drafts, conversations, socket } = await setup();
    const refreshed = conversations.refresh();
    socket().reply("conversation.list", [conversation(5)]);
    await refreshed;
    await expectDiscarded(drafts);
  });

  it("does not come back from an image still being reduced", async () => {
    let reduced!: (file: File) => void;
    shrink.mockImplementation(() => new Promise<File>((done) => (reduced = done)));
    const drafts = new DraftStore();
    drafts.add(4, [new File(["x"], "a.jpg")]);
    drafts.discard(4);
    reduced(new File(["x"], "a.jpg"));
    await settle();
    expect(drafts.of(4)).toEqual([]);
    expect(uploads).toEqual([]);
  });
});

it("shows an image that cannot be written again, and sends nothing", async () => {
  shrink.mockRejectedValue(new Error("broken"));
  const drafts = new DraftStore();
  drafts.add(4, [new File(["x"], "a.jpg")]);
  await settle();
  expect(drafts.of(4)[0].error).toBe("unreadable");
  expect(drafts.of(4)[0].id).toBeUndefined();
  expect(uploads).toEqual([]);
});

it("shows a HEIC photo refused, and sends nothing", async () => {
  shrink.mockRejectedValue(new HeicError());
  const drafts = new DraftStore();
  drafts.add(4, [new File(["x"], "a.jpg", { type: "image/jpeg" })]);
  await settle();
  expect(drafts.of(4)[0].error).toBe("heic");
  expect(drafts.of(4)[0].id).toBeUndefined();
  expect(uploads).toEqual([]);
});
