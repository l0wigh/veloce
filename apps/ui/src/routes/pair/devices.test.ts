import { describe, expect, it } from "vitest";
import { fakeClient, settle } from "../../lib/stores/fake";
import { DeviceList } from "./devices.svelte";

const device = (id: number, current = false) => ({
  id,
  name: `d${id}`,
  created_at: 1,
  last_seen_at: id,
  current,
});

async function setup() {
  const fake = fakeClient();
  fake.client.start();
  fake.socket().accept();
  const devices = new DeviceList(fake.client);
  devices.watch();
  fake.socket().reply("device.list", [device(2), device(1, true), device(3)]);
  await settle();
  return { ...fake, devices };
}

describe("DeviceList", () => {
  it("shows this device first and follows notifications", async () => {
    const { devices, socket, client } = await setup();
    expect(devices.sorted.map((d) => d.id)).toEqual([1, 3, 2]);
    socket().notify("device_paired", { device: device(4) });
    expect(devices.added.map((d) => d.id)).toEqual([4]);
    socket().notify("device_revoked", { id: 4 });
    expect(devices.added).toEqual([]);
    expect(devices.list).toHaveLength(3);
    client.stop();
  });

  it("revokes all the others", async () => {
    const { devices, socket, client } = await setup();
    const done = devices.revokeOthers();
    socket().reply("device.list", [device(1, true), device(2), device(3)]);
    for (let i = 0; i < 2; i++) {
      await settle();
      socket().reply("device.revoke", true);
    }
    await done;
    expect(socket().sent.filter((r) => r.method === "device.revoke").map((r) => r.params.id)).toEqual(
      [2, 3],
    );
    expect(devices.list.map((d) => d.id)).toEqual([1]);
    client.stop();
  });

  it("accepts losing the connection when revoking itself", async () => {
    const { devices, socket, client } = await setup();
    const self = devices.revoke(1);
    socket().drop();
    await expect(self).resolves.toBeUndefined();
    client.stop();
  });

  it("reports a connection lost while revoking another", async () => {
    const { devices, socket, client } = await setup();
    const other = devices.revoke(2);
    socket().drop();
    await expect(other).rejects.toThrow();
    expect(devices.list).toHaveLength(3);
    client.stop();
  });
});
