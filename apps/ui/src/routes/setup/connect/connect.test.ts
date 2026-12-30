import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fakeClient, type Request } from "../../../lib/stores/fake";
import { Installer } from "./installer.svelte";
import { KeyForm } from "./key.svelte";
import { SignInFlow, type Store } from "./signin.svelte";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

function server() {
  const fake = fakeClient();
  fake.client.start();
  fake.socket().accept();
  const sent = (method: string): Request[] =>
    fake.sockets.flatMap((s) => s.sent).filter((r) => r.method === method);
  return { ...fake, sent };
}
const tick = (ms = 0) => vi.advanceTimersByTimeAsync(ms);
const verdict = (v: string) => ({ verdict: v, detail: null });

describe("a key", () => {
  const form = (can = true) => {
    const s = server();
    const key = new KeyForm(s.client, "openai", () => can);
    key.edit("  sk-test ");
    return { ...s, key };
  };

  it("is stored once found good, then forgotten", async () => {
    const { key, socket, sent } = form();
    const done = key.submit();
    void key.submit();
    expect(sent("provider.check_key")).toHaveLength(1);
    socket().reply("provider.check_key", verdict("valid"));
    await tick();
    expect(sent("provider.set_key")[0].params).toEqual({ provider: "openai", key: "sk-test" });
    socket().reply("provider.set_key", null);
    await done;
    expect([key.phase, key.verified, key.key]).toEqual(["saved", true, ""]);
  });

  it.each(["refused", "unreachable"])("is not stored when %s", async (v) => {
    const { key, socket, sent } = form();
    const done = key.submit();
    socket().reply("provider.check_key", verdict(v));
    await done;
    expect(key.phase).toBe(v);
    expect(await key.saveUnchecked()).toBe(false);
    expect(sent("provider.set_key")).toEqual([]);
  });

  it.each([true, false])("that cannot be checked is stored on demand (%s)", async (can) => {
    const { key, socket, sent } = form(can);
    const done = key.submit();
    if (can) socket().reply("provider.check_key", verdict("unknown"));
    await done;
    expect(key.phase).toBe("unknown");
    expect(sent("provider.check_key")).toHaveLength(can ? 1 : 0);
    const saved = key.saveUnchecked();
    socket().reply("provider.set_key", null);
    expect(await saved).toBe(true);
    expect([key.phase, key.verified]).toEqual(["saved", false]);
  });

  it("ignores an answer about a key edited or left meanwhile", async () => {
    for (const leave of [(k: KeyForm) => k.edit("other"), (k: KeyForm) => k.dispose()]) {
      const { key, socket, sent } = form();
      const done = key.submit();
      leave(key);
      socket().reply("provider.check_key", verdict("valid"));
      await done;
      expect(sent("provider.set_key")).toEqual([]);
    }
  });
});

const waiting = (over = {}) => ({
  phase: "waiting",
  url: "https://example.test/auth",
  user_code: null,
  wants_code: true,
  expires_at: null,
  ...over,
});
const signIn = (step: object, id = "a1") => ({ id, provider: "claude-code", step });

function memory(): Store & { map: Map<string, string> } {
  const map = new Map<string, string>();
  return {
    map,
    getItem: (k) => map.get(k) ?? null,
    setItem: (k, v) => void map.set(k, v),
    removeItem: (k) => void map.delete(k),
  };
}

describe("a sign-in", () => {
  async function started(step: object = waiting(), store = memory()) {
    const s = server();
    const done = vi.fn();
    const flow = new SignInFlow(s.client, "claude-code", { done }, store);
    const start = flow.start();
    void flow.start();
    s.socket().reply("signin.start", signIn(step));
    await start;
    return { ...s, flow, done, store };
  }

  it("starts once on a double click and asks one call at a time", async () => {
    const { flow, sent } = await started();
    void flow.start();
    expect(sent("signin.start")).toHaveLength(1);
    await tick(5000);
    expect(sent("signin.get")).toHaveLength(1);
  });

  it("ends by itself, without a code", async () => {
    const { flow, socket, sent, done, store } = await started();
    await tick(1000);
    socket().reply("signin.get", signIn({ phase: "done" }));
    await tick(5000);
    expect(flow.step?.phase).toBe("done");
    expect(done).toHaveBeenCalledOnce();
    expect(sent("signin.get")).toHaveLength(1);
    expect(store.map.size).toBe(0);
    flow.dispose();
    expect(sent("signin.cancel")).toEqual([]);
  });

  it("sends the code and ignores an answer asked before it", async () => {
    const { flow, socket, sent } = await started();
    await tick(1000);
    const code = flow.code(" abc ");
    void flow.code("abc");
    socket().reply("signin.code", signIn({ phase: "checking" }));
    await code;
    socket().reply("signin.get", signIn(waiting()));
    await tick();
    expect(sent("signin.code")).toHaveLength(1);
    expect(sent("signin.code")[0].params).toEqual({ id: "a1", code: "abc" });
    expect(flow.step?.phase).toBe("checking");
  });

  it("goes on after a cut of the connection", async () => {
    const { flow, socket, sent } = await started();
    await tick(1000);
    socket().drop();
    await tick(1500);
    socket().accept();
    await tick();
    expect(sent("signin.get")).toHaveLength(2);
    socket().reply("signin.get", signIn({ phase: "checking" }));
    await tick();
    expect([flow.step?.phase, flow.over]).toEqual(["checking", false]);
    expect(sent("signin.start")).toHaveLength(1);
  });

  it("is over when the server does not know the id", async () => {
    const { flow, socket, sent, store } = await started();
    await tick(1000);
    socket().fail("signin.get", "over");
    await tick(5000);
    expect([flow.over, flow.active]).toEqual([true, false]);
    expect(sent("signin.get")).toHaveLength(1);
    expect(store.map.size).toBe(0);
  });

  it("is cancelled on leaving, even when the start answers late", async () => {
    const { flow, sent } = await started();
    flow.dispose();
    expect(sent("signin.cancel")[0].params).toEqual({ id: "a1" });

    const s = server();
    const early = new SignInFlow(s.client, "claude-code", {}, memory());
    const start = early.start();
    early.dispose();
    s.socket().reply("signin.start", signIn(waiting(), "b2"));
    await start;
    expect(s.sent("signin.cancel")[0].params).toEqual({ id: "b2" });
    await tick(5000);
    expect(s.sent("signin.get")).toEqual([]);
  });

  it("never offers a link that is not https", async () => {
    const { flow, sent } = await started(waiting({ url: "javascript:alert(1)" }));
    expect(flow.step).toMatchObject({ phase: "failed", reason: "broken" });
    expect(sent("signin.cancel")).toHaveLength(1);
  });

  it("is taken up again by a reloaded page, without a new start", async () => {
    const before = await started();
    const s = server();
    const flow = new SignInFlow(s.client, "claude-code", {}, before.store);
    flow.resume();
    await tick();
    s.socket().reply("signin.get", signIn(waiting()));
    await tick();
    expect(flow.step?.phase).toBe("waiting");
    expect(s.sent("signin.start")).toEqual([]);
    expect([...before.store.map.values()].join()).not.toContain("https");
  });

  it("forgets quietly a sign-in that is gone at reload", async () => {
    const before = await started();
    const s = server();
    const flow = new SignInFlow(s.client, "claude-code", {}, before.store);
    flow.resume();
    await tick();
    s.socket().fail("signin.get", "over");
    await tick();
    expect([flow.step, flow.over]).toEqual([null, false]);
  });
});

describe("an installation", () => {
  const status = (over = {}) => [{ name: "claude-code", installing: false, installed: true, ...over }];
  function begun() {
    const s = server();
    const ended = vi.fn();
    const installer = new Installer(s.client, "claude-code", ended);
    return { ...s, installer, ended };
  }

  it("follows its own lines and end, once", async () => {
    const { installer, socket, sent, ended } = begun();
    void installer.install();
    void installer.install();
    expect(sent("providers.install")).toHaveLength(1);
    socket().reply("providers.install", { started: true });
    socket().notify("providers.install", { phase: "line", provider: "mistral-vibe", text: "no" });
    socket().notify("providers.install", { phase: "line", provider: "claude-code", text: "one" });
    expect(installer.log).toEqual(["one"]);
    socket().notify("providers.install", { phase: "failed", provider: "claude-code", text: "why" });
    expect([installer.running, installer.failed?.detail]).toEqual([false, "why"]);
    await tick(10_000);
    expect(sent("providers.status")).toEqual([]);
    expect(ended).toHaveBeenCalledOnce();
  });

  it.each([true, false])("reads a missed end from the status (installed: %s)", async (ok) => {
    const { installer, socket, ended } = begun();
    installer.follow();
    await tick(3000);
    socket().reply("providers.status", status({ installing: true }));
    await tick(3000);
    socket().reply("providers.status", status({ installed: ok }));
    await tick();
    expect([installer.running, installer.done, !!installer.failed]).toEqual([false, ok, !ok]);
    expect(ended).toHaveBeenCalledOnce();
  });

  it("asks nothing more once left", async () => {
    const { installer, sent } = begun();
    installer.follow();
    installer.dispose();
    await tick(10_000);
    expect(sent("providers.status")).toEqual([]);
  });
});
