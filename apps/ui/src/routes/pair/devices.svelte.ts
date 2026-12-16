// The paired devices, as the Devices screen shows them.
import type { Device } from "../../lib/proto/Device";
import { DISCONNECTED, RpcError, type RpcClient } from "../../lib/rpc/client";

export class DeviceList {
  list = $state.raw<Device[]>([]);
  loaded = $state(false);
  error = $state.raw<unknown>(null);
  /** Paired while the screen was open. */
  added = $state.raw<Device[]>([]);

  /** This device first, then the most recently seen. */
  readonly sorted = $derived(
    [...this.list].sort(
      (a, b) => Number(b.current) - Number(a.current) || b.last_seen_at - a.last_seen_at,
    ),
  );
  readonly others = $derived(this.list.filter((d) => !d.current));

  constructor(private readonly client: RpcClient) {}

  /** Loads the list and keeps it up to date; returns how to stop. */
  watch(): () => void {
    const stop = [
      this.client.onReady(() => void this.load()),
      this.client.onNotification((n) => {
        if (n.method === "device_paired") {
          const { device } = n.params;
          this.list = [...this.list.filter((d) => d.id !== device.id), device];
          this.added = [...this.added.filter((d) => d.id !== device.id), device];
        } else if (n.method === "device_revoked") {
          this.forget(n.params.id);
        }
      }),
    ];
    void this.load();
    return () => stop.forEach((fn) => fn());
  }

  async load() {
    try {
      this.list = await this.client.call("device.list");
      this.loaded = true;
      this.error = null;
    } catch (e) {
      this.error = e;
    }
  }

  async rename(id: number, name: string) {
    const device = await this.client.call("device.rename", { id, name });
    this.list = this.list.map((d) => (d.id === id ? device : d));
    this.added = this.added.map((d) => (d.id === id ? device : d));
  }

  async revoke(id: number) {
    const current = this.list.some((d) => d.id === id && d.current);
    try {
      await this.client.call("device.revoke", { id });
    } catch (e) {
      // Revoking this very device closes the connection before the answer.
      if (!(current && e instanceof RpcError && e.code === DISCONNECTED)) throw e;
    }
    this.forget(id);
  }

  async revokeOthers() {
    // The list may have changed since it was shown.
    this.list = await this.client.call("device.list");
    for (const device of this.others) await this.revoke(device.id);
  }

  private forget(id: number) {
    this.list = this.list.filter((d) => d.id !== id);
    this.added = this.added.filter((d) => d.id !== id);
  }
}
