import { afterEach, describe, expect, it, vi } from "vitest";
import source from "../pwa/push-sw.js?raw";
import { support, watchPush } from "./push";

type Listener = (event: unknown) => void;

function worker(windows: object[]) {
  const listeners: Record<string, Listener> = {};
  const self = {
    addEventListener: (name: string, fn: Listener) => (listeners[name] = fn),
    skipWaiting: vi.fn(),
    registration: { showNotification: vi.fn(async () => {}) },
    clients: { matchAll: vi.fn(async () => windows), openWindow: vi.fn(async () => {}) },
  };
  new Function("self", source)(self);
  const fire = async (name: string, event: object) => {
    let done: unknown;
    listeners[name]!({ waitUntil: (p: unknown) => (done = p), ...event });
    await done;
  };
  return { self, listeners, fire };
}

const click = (data: unknown) => ({ notification: { close: vi.fn(), data } });

describe("notification worker", () => {
  it("handles no request", () => {
    expect(Object.keys(worker([]).listeners).sort()).toEqual(["install", "notificationclick", "push"]);
  });

  it("keeps one notification per conversation", async () => {
    const sw = worker([]);
    const json = () => ({ title: "coder", body: "done", conversation: 4 });
    await sw.fire("push", { data: { json } });
    expect(sw.self.registration.showNotification).toHaveBeenCalledWith(
      "coder",
      expect.objectContaining({ tag: "veloce-4", body: "done" }),
    );
  });

  it("opens only a conversation, never an address of the message", async () => {
    const sw = worker([]);
    await sw.fire("notificationclick", click({ conversation: "https://evil.example" }));
    expect(sw.self.clients.openWindow).toHaveBeenLastCalledWith("/");
    await sw.fire("notificationclick", click({ conversation: 4 }));
    expect(sw.self.clients.openWindow).toHaveBeenLastCalledWith("/c/4");
  });

  it("brings an open window to the front", async () => {
    const window = { url: "https://v.example/bots", focus: vi.fn(async () => {}), postMessage: vi.fn() };
    const sw = worker([window]);
    await sw.fire("notificationclick", click({ conversation: 4 }));
    expect(window.focus).toHaveBeenCalled();
    expect(window.postMessage).toHaveBeenCalledWith({ type: "veloce-open", path: "/c/4" });
    expect(sw.self.clients.openWindow).not.toHaveBeenCalled();
  });
});

describe("push in the page", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("answers only for the conversation a visible window shows", () => {
    let hear!: Listener;
    const call = vi.fn(async () => null);
    const client = { onNotification: (fn: Listener) => (hear = fn), call };
    vi.stubGlobal("navigator", {});
    const page = { visibilityState: "visible" };
    vi.stubGlobal("document", page);
    watchPush(client as never, () => "/c/4", () => {});
    const ask = (conversation: number) =>
      hear({ method: "presence_asked", params: { conversation, ask: 9 } });
    ask(5);
    page.visibilityState = "hidden";
    ask(4);
    expect(call).not.toHaveBeenCalled();
    page.visibilityState = "visible";
    ask(4);
    expect(call).toHaveBeenCalledWith("push.seen", { ask: 9 });
  });

  it("says why it cannot work", () => {
    vi.stubGlobal("window", { isSecureContext: false });
    expect(support()).toBe("insecure");
    vi.stubGlobal("window", { isSecureContext: true });
    vi.stubGlobal("navigator", { userAgent: "iPhone" });
    expect(support()).toBe("ios");
    vi.stubGlobal("navigator", { userAgent: "Firefox" });
    expect(support()).toBe("unsupported");
  });
});
