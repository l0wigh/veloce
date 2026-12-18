// The update of the server: one state, the same in every window.
import type { UpdateStatus } from "../proto/UpdateStatus";
import type { RpcClient } from "../rpc/client";

export class UpdateStore {
  status = $state.raw<UpdateStatus | null>(null);
  /** Of the server last connected to. */
  private version: string | null = null;

  constructor(
    private readonly client: RpcClient,
    /** The server came back as another version: this page is the old one. */
    onNewVersion: () => void = () => {},
  ) {
    client.onNotification((n) => {
      if (n.method === "update") this.status = n.params;
    });
    client.onReady((info) => {
      const before = this.version;
      this.version = info.version;
      if (before !== null && before !== info.version) onNewVersion();
      if (client.can("update.status")) void this.load().catch(() => {});
      else this.status = null;
    });
  }

  /** Looks for a release (limited by the server), or just reads the status. */
  private async load() {
    if (this.client.can("update.check")) {
      try {
        this.status = await this.client.call("update.check", { quiet: true });
        return;
      } catch {
        // Refused, or no network: the known status will do.
      }
    }
    this.status = await this.client.call("update.status");
  }

  /** Asks the release source now. */
  async check() {
    this.status = await this.client.call("update.check");
    return this.status;
  }

  async install(when: "now" | "idle") {
    const { status, busy } = await this.client.call("update.install", { when });
    this.status = status;
    return busy.length === 0;
  }

  async cancel() {
    this.status = await this.client.call("update.cancel");
  }

  clear() {
    this.status = null;
  }
}
