import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fakeClient, settle } from "../stores/fake";
import { DISCONNECTED, UNKNOWN_METHOD } from "./client";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe("RpcClient", () => {
  it("queues calls until the server has said hello", async () => {
    const { client, socket } = fakeClient();
    client.start();
    const names = client.call("bot.list");
    expect(socket().sent).toEqual([]);
    socket().accept(["bot.list"]);
    expect(client.status).toBe("open");
    expect(client.can("bot.list")).toBe(true);
    expect(client.can("bot.create")).toBe(false);
    socket().reply("bot.list", ["coder"]);
    await expect(names).resolves.toEqual(["coder"]);
  });

  it("rejects with the server's error", async () => {
    const { client, socket } = fakeClient();
    client.start();
    socket().accept();
    const call = client.call("fs.list", {});
    socket().fail("fs.list", "unknown method: fs.list", UNKNOWN_METHOD);
    await expect(call).rejects.toMatchObject({ code: UNKNOWN_METHOD });
  });

  it("reconnects with a growing delay and drops the calls in flight", async () => {
    const { client, sockets, socket } = fakeClient();
    const ready = vi.fn();
    const drops = vi.fn();
    client.onReady(ready);
    client.onDrop(drops);
    client.start();
    socket().accept();
    const call = client.call("bot.list");
    socket().drop();
    await expect(call).rejects.toMatchObject({ code: DISCONNECTED });
    expect(drops).toHaveBeenLastCalledWith(true);
    expect(client.status).toBe("waiting");

    vi.advanceTimersByTime(100);
    expect(sockets).toHaveLength(2);
    socket().drop();
    expect(drops).toHaveBeenLastCalledWith(false);
    vi.advanceTimersByTime(100);
    expect(sockets).toHaveLength(2);
    vi.advanceTimersByTime(100);
    expect(sockets).toHaveLength(3);
    socket().accept();
    expect(ready).toHaveBeenCalledTimes(2);
  });

  it("hands over notifications", () => {
    const { client, socket } = fakeClient();
    const heard = vi.fn();
    client.onNotification(heard);
    client.start();
    socket().accept();
    socket().notify("device_revoked", { id: 2 });
    expect(heard).toHaveBeenCalledWith(
      expect.objectContaining({ method: "device_revoked", params: { id: 2 } }),
    );
  });

  it("gives up on a socket that does not answer after a wake", async () => {
    const { client, socket } = fakeClient();
    client.start();
    socket().accept();
    const first = socket();
    client.wake();
    vi.advanceTimersByTime(5000);
    await settle();
    expect(first.closed).toBe(true);
    expect(client.status).not.toBe("open");
  });

  it("stops for good and rejects what waits", async () => {
    const { client, sockets } = fakeClient();
    client.start();
    const call = client.call("bot.list");
    client.stop();
    await expect(call).rejects.toMatchObject({ code: DISCONNECTED });
    vi.advanceTimersByTime(60_000);
    expect(sockets).toHaveLength(1);
  });
});
