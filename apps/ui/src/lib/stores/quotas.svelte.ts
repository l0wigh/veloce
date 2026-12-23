// The last global subscription quotas. Empty windows mean unavailable, never 0%.
import { finitePercent } from "../quota";
import type { QuotaStatus } from "../proto/QuotaStatus";
import type { RpcClient } from "../rpc/client";

export class QuotaStore {
  list = $state.raw<QuotaStatus[]>([]);
  loaded = $state(false);
  refreshing = $state(false);
  private generation = 0;
  private revision = 0;

  constructor(private readonly client: RpcClient) {
    client.onNotification((n) => {
      if (n.method === "quotas") this.notified(n.params.quotas);
    });
    client.onReady(() => {
      if (client.can("quotas.get")) void this.refresh();
      else this.clear();
    });
  }

  /** Highest finite reported use, for the small global gauge. Null if unknown. */
  get highest(): number | null {
    const values = this.list
      .flatMap((q) => q.windows.map((w) => finitePercent(w.used_percent)))
      .filter((value): value is number => value !== null);
    return values.length ? Math.max(...values) : null;
  }

  get unavailable(): boolean {
    return this.loaded && this.highest === null;
  }

  async refresh() {
    if (this.refreshing || !this.client.can("quotas.get")) return;
    this.refreshing = true;
    const generation = this.generation;
    const revision = this.revision;
    try {
      const list = await this.client.call("quotas.get");
      if (generation === this.generation && revision === this.revision) this.replace(list);
    } catch {
      // Keep the last real snapshot during a transient disconnection.
    } finally {
      if (generation === this.generation) {
        this.refreshing = false;
        this.loaded = true;
      }
    }
  }

  clear() {
    this.generation += 1;
    this.revision += 1;
    this.list = [];
    this.loaded = false;
    this.refreshing = false;
  }

  private replace(list: QuotaStatus[]) {
    this.list = list;
    this.loaded = true;
  }

  private notified(list: QuotaStatus[]) {
    this.revision += 1;
    this.replace(list);
  }
}
