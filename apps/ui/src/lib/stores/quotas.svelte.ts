// The last global subscription quotas. Empty windows mean unavailable, never 0%.
import type { QuotaStatus } from "../proto/QuotaStatus";
import type { RpcClient } from "../rpc/client";

/** The longest delay a timer takes: past it, it would fire at once. */
const LONGEST = 2 ** 31 - 1;

export class QuotaStore {
  list = $state.raw<QuotaStatus[]>([]);
  loaded = $state(false);
  refreshing = $state(false);
  private generation = 0;
  private revision = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly client: RpcClient) {
    client.onNotification((n) => {
      if (n.method === "quotas") this.notified(n.params.quotas);
    });
    client.onReady(() => {
      if (client.can("quotas.get")) void this.refresh();
      else this.clear();
    });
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
    clearTimeout(this.timer);
    this.list = [];
    this.loaded = false;
    this.refreshing = false;
  }

  private replace(list: QuotaStatus[]) {
    this.list = list;
    this.loaded = true;
    this.expire();
  }

  // As the server does: a window that has reset is left out, its percentage
  // says nothing any more. Nothing is sent when it happens, so a page left
  // open sees to it.
  private expire() {
    clearTimeout(this.timer);
    const now = Date.now();
    const over = (at: number | undefined) => at !== undefined && at * 1000 <= now;
    if (this.list.some((q) => q.windows.some((w) => over(w.resets_at))))
      this.list = this.list.map((q) => ({ ...q, windows: q.windows.filter((w) => !over(w.resets_at)) }));
    const resets = this.list.flatMap((q) => q.windows.flatMap((w) => w.resets_at ?? []));
    if (resets.length)
      this.timer = setTimeout(() => this.expire(), Math.min(Math.min(...resets) * 1000 - now, LONGEST));
  }

  private notified(list: QuotaStatus[]) {
    this.revision += 1;
    this.replace(list);
  }
}
