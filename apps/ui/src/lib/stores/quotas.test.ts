import { describe, expect, it } from "vitest";
import { fakeClient, settle } from "./fake";
import { highestUse, mostUsed } from "../quota";
import { QuotaStore } from "./quotas.svelte";

const highest = (store: QuotaStore) => {
  const top = mostUsed(store.list);
  return top ? highestUse(top) : null;
};

const quotas = [
  {
    provider: "claude-code",
    kind: "claude_code",
    updated_at: 100,
    windows: [
      { kind: "five_hour", used_percent: 12.5, resets_at: 200 },
      { kind: "weekly", used_percent: 40, resets_at: 300 },
    ],
  },
  {
    provider: "opencode-go",
    kind: "opencode_go",
    windows: [{ kind: "monthly", used_percent: 75 }],
  },
];

describe("QuotaStore", () => {
  it("loads on ready and follows global notifications", async () => {
    const { client, socket } = fakeClient();
    const store = new QuotaStore(client);
    client.start();
    socket().accept(["quotas.get"]);
    socket().reply("quotas.get", quotas);
    await settle();
    expect(store.list).toEqual(quotas);
    expect(highest(store)).toBe(75);

    const next = [{ ...quotas[0], windows: [{ kind: "five_hour", used_percent: 90 }] }];
    socket().notify("quotas", { quotas: next });
    expect(store.list).toEqual(next);
    expect(highest(store)).toBe(90);
    client.stop();
  });

  it("does not turn missing data into zero and coalesces refreshes", async () => {
    const { client, socket } = fakeClient();
    const store = new QuotaStore(client);
    client.start();
    socket().accept(["quotas.get"]);
    const empty = [{ provider: "claude-code", kind: "claude_code", windows: [] }];
    socket().reply("quotas.get", empty);
    await settle();
    expect(highest(store)).toBeNull();

    const before = socket().sent.filter((r) => r.method === "quotas.get").length;
    const first = store.refresh();
    const second = store.refresh();
    expect(socket().sent.filter((r) => r.method === "quotas.get")).toHaveLength(before + 1);
    socket().reply("quotas.get", quotas);
    await Promise.all([first, second]);
    expect(highest(store)).toBe(75);
    client.stop();
  });

  it("keeps the last real snapshot when a refresh fails and clears on sign-out", async () => {
    const { client, socket } = fakeClient();
    const store = new QuotaStore(client);
    client.start();
    socket().accept(["quotas.get"]);
    socket().reply("quotas.get", quotas);
    await settle();
    const refreshing = store.refresh();
    socket().fail("quotas.get", "offline");
    await refreshing;
    expect(store.list).toEqual(quotas);
    store.clear();
    expect(store.list).toEqual([]);
    expect(store.loaded).toBe(false);
    client.stop();
  });

  it("ignores non-finite readings instead of turning them into zero", async () => {
    const { client, socket } = fakeClient();
    const store = new QuotaStore(client);
    client.start();
    socket().accept(["quotas.get"]);
    const invalid = [{
      provider: "claude-code",
      kind: "claude_code",
      windows: [
        { kind: "five_hour", used_percent: Number.NaN },
        { kind: "weekly", used_percent: Number.POSITIVE_INFINITY },
      ],
    }];
    socket().reply("quotas.get", invalid);
    await settle();
    expect(highest(store)).toBeNull();

    socket().notify("quotas", { quotas: [
      ...invalid,
      { provider: "opencode-go", kind: "opencode_go", windows: [{ kind: "monthly", used_percent: 70 }] },
    ] });
    expect(highest(store)).toBe(70);
    client.stop();
  });

  it("stays empty on a server without the method", async () => {
    const { client, socket } = fakeClient();
    const store = new QuotaStore(client);
    client.start();
    socket().accept([]);
    await settle();
    expect(store.list).toEqual([]);
    expect(store.loaded).toBe(false);
    client.stop();
  });

  it("does not let an old answer overwrite a newer notification or a sign-out", async () => {
    const { client, socket } = fakeClient();
    const store = new QuotaStore(client);
    client.start();
    socket().accept(["quotas.get"]);
    const initial = store.refresh();
    const newer = [{ ...quotas[0], windows: [{ kind: "five_hour", used_percent: 99 }] }];
    socket().notify("quotas", { quotas: newer });
    socket().reply("quotas.get", quotas);
    await initial;
    expect(store.list).toEqual(newer);

    const pending = store.refresh();
    store.clear();
    socket().reply("quotas.get", quotas);
    await pending;
    expect(store.list).toEqual([]);
    expect(store.loaded).toBe(false);
    client.stop();
  });
});
