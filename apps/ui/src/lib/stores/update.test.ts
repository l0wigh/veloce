import { describe, expect, it, vi } from "vitest";
import { DraftStore } from "./drafts.svelte";
import { fakeClient, settle } from "./fake";
import { UpdateStore } from "./update.svelte";

const status = { state: "available", current: "1", offered: "2", error: null, how: "service" };

function hello(socket: ReturnType<ReturnType<typeof fakeClient>["socket"]>, version: string) {
  socket.onopen?.({});
  socket.reply("server.hello", {
    version,
    protocol: 1,
    capabilities: ["update.status"],
    default_folder: "/w",
  });
}

describe("UpdateStore", () => {
  it("follows the server, and tells once that it changed version", async () => {
    const { client, socket } = fakeClient();
    const changed = vi.fn();
    const updates = new UpdateStore(client, changed);
    client.start();
    hello(socket(), "1");
    socket().reply("update.status", status);
    await settle();
    expect(updates.status?.offered).toBe("2");
    socket().notify("update", { ...status, state: "restarting" });
    expect(updates.status?.state).toBe("restarting");

    for (const version of ["1", "2", "2"]) {
      socket().drop();
      client.wake();
      hello(socket(), version);
    }
    expect(changed).toHaveBeenCalledTimes(1);
    client.stop();
  });

  it("says when now was refused", async () => {
    const { client, socket } = fakeClient();
    const updates = new UpdateStore(client);
    client.start();
    hello(socket(), "1");
    const installing = updates.install("now");
    socket().reply("update.install", { status, busy: [{ conversation: 1, state: "running" }] });
    expect(await installing).toBe(false);
    client.stop();
  });
});

describe("drafts across a reload", () => {
  it("brings back the text and the uploaded files, once", () => {
    const kept = new Map<string, string>();
    vi.stubGlobal("sessionStorage", {
      getItem: (key: string) => kept.get(key) ?? null,
      setItem: (key: string, value: string) => kept.set(key, value),
      removeItem: (key: string) => kept.delete(key),
    });
    const before = new DraftStore();
    before.setText(1, "half a sentence");
    before.files[1] = [
      { key: 0, name: "a.png", size: 1, image: true, progress: 1, id: "x" },
      { key: 1, name: "b.png", size: 1, image: true, progress: 0.5 },
    ];
    before.save();
    const after = new DraftStore();
    expect(after.text(1)).toBe("half a sentence");
    expect(after.of(1).map((f) => f.name)).toEqual(["a.png"]);
    expect(new DraftStore().text(1)).toBe("");
    vi.unstubAllGlobals();
  });
});
