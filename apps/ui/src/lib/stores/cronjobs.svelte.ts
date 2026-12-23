// The cron jobs of the bots, as `cron.list` gives them.
// No notification carries them yet: the list is fetched when the server is
// ready, refreshed after each action, and by the page while it is open.
import type { CronJob } from "../proto/CronJob";
import type { Overlap } from "../proto/Overlap";
import type { TaskInfo } from "../proto/TaskInfo";
import type { RpcClient } from "../rpc/client";

/** What `cron.add` asks, without the optional flags. */
export interface CronDraft {
  bot: string;
  name: string;
  schedule: string;
  prompt: string;
  conversation?: string;
  on_overlap?: Overlap;
}

export class CronStore {
  list = $state.raw<CronJob[]>([]);
  /** False until a `cron.list` answered: an empty list is then really empty. */
  loaded = $state(false);

  constructor(private readonly client: RpcClient) {
    client.onReady(() => {
      if (client.can("cron.list")) void this.refresh().catch(() => {});
      else this.clear();
    });
  }

  async refresh() {
    this.list = await this.client.call("cron.list", {});
    this.loaded = true;
  }

  async add(draft: CronDraft) {
    await this.client.call("cron.add", draft);
    await this.refresh();
  }

  async remove(id: string) {
    await this.client.call("cron.remove", { id });
    await this.refresh();
  }

  async enable(id: string, enabled: boolean) {
    await this.client.call("cron.enable", { id, enabled });
    await this.refresh();
  }

  /** Runs the job now; answers the ticket of the run. */
  async run(id: string): Promise<TaskInfo> {
    const task = await this.client.call("cron.run", { id });
    await this.refresh();
    return task;
  }

  clear() {
    this.list = [];
    this.loaded = false;
  }
}
