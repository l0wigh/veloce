// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatStore } from "./chats.svelte";
import { fakeClient, settle } from "./fake";
import { VoiceStore } from "./voice.svelte";

const ears = vi.hoisted(() => [] as { listening: boolean; muted: boolean }[]);
const mouths = vi.hoisted(() => [] as unknown[]);
vi.mock("../voice/open", async (real) => ({
  ...(await real<typeof import("../voice/open")>()),
  keepAwake: () => () => {},
  openEars: () => {
    const one = { listening: false, muted: false };
    ears.push(one);
    return {
      start: async () => void (one.listening = true),
      stop: () => void (one.listening = false),
      setMuted: (on: boolean) => void (one.muted = on),
      setGuarded() {},
      setPtt() {},
    };
  },
  openMouth: (_: unknown, who?: unknown) => {
    mouths.push(who);
    return { start() {}, stop() {}, close() {}, pause() {}, resume() {}, say() {} };
  },
}));

const status = { input: { engine: "browser" }, output: { engine: "browser" }, packages: [], voices: [] };
const methods = ["voice.status", "voice.warm"];

function setup() {
  const { client, socket } = fakeClient();
  const store = new VoiceStore(client, { views: {} } as unknown as ChatStore, {
    failed: () => {},
    words: () => ({ permission: "", question: "" }),
  });
  client.start();
  socket().accept(methods);
  const name = () =>
    (socket().sent.filter((r) => r.method === "voice.warm").at(-1)?.params as { call: string }).call;
  return { client, socket, store, name };
}
const listening = () => ears.filter((e) => e.listening).length;

beforeEach(() => void (ears.length = 0));
afterEach(() => vi.unstubAllGlobals());

describe("VoiceStore", () => {
  it("speaks with the bot of the conversation", async () => {
    const { client } = fakeClient();
    const chats = { views: { 7: { conversation: { bot: "jo" } } } } as unknown as ChatStore;
    const store = new VoiceStore(client, chats, {
      failed: () => {},
      words: () => ({ permission: "", question: "" }),
    });
    store.status = status as never;
    mouths.length = 0;
    // The rest of the call needs a whole conversation.
    await store.begin(7).catch(() => {});
    expect(mouths).toEqual([{ bot: "jo" }]);
    store.end();
  });

  it("opens one microphone when asked twice before the status is known", async () => {
    const { client, socket, store } = setup();
    void store.begin(1);
    void store.begin(1);
    socket().reply("voice.status", status);
    socket().reply("voice.status", status);
    await settle();
    expect(listening()).toBe(1);
    store.end();
    await settle();
    expect(listening()).toBe(0);
    client.stop();
  });

  it("begins over plain HTTP too, where there is no `randomUUID`", async () => {
    const { getRandomValues } = crypto;
    vi.stubGlobal("crypto", { getRandomValues: getRandomValues.bind(crypto) });
    const { client, store, name } = setup();
    store.status = status as never;
    await store.begin(1);
    expect(listening()).toBe(1);
    expect(name()).toMatch(/^[0-9a-f-]{7,40}$/);
    store.end();
    client.stop();
  });

  it("does not listen once left before it began", async () => {
    const { client, socket, store } = setup();
    void store.begin(1);
    store.end();
    socket().reply("voice.status", status);
    await settle();
    expect(store.call).toBeNull();
    expect(ears).toHaveLength(0);
    client.stop();
  });

  it("gives way to a call begun elsewhere, after its own", async () => {
    const { client, socket, store, name } = setup();
    store.status = status as never;
    await store.begin(1);
    // Begun just before ours: it is the other one that ends.
    socket().notify("voice.call", { call: "before" });
    expect(listening()).toBe(1);
    socket().notify("voice.call", { call: name() });
    expect(listening()).toBe(1);
    socket().notify("voice.call", { call: "after" });
    expect(listening()).toBe(0);
    expect(store.call).toBeNull();
    expect(store.refused).toEqual({ conversation: 1, problem: "elsewhere" });
    client.stop();
  });

  it("does not listen behind another application, on a phone", async () => {
    vi.stubGlobal("matchMedia", () => ({ matches: true }));
    const { client, store } = setup();
    store.status = status as never;
    await store.begin(1);
    const show = (state: string) => {
      Object.defineProperty(document, "visibilityState", { value: state, configurable: true });
      document.dispatchEvent(new Event("visibilitychange"));
    };
    show("hidden");
    expect(ears[0].muted).toBe(true);
    show("visible");
    expect(ears[0].muted).toBe(false);
    // Muted by hand, it stays so.
    store.call?.toggleMute();
    show("hidden");
    show("visible");
    expect(ears[0].muted).toBe(true);
    store.end();
    client.stop();
  });
});
