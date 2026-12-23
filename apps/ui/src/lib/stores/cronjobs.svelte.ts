// The cron jobs of the bots, as `cron.list` gives them.
// No notification carries them yet: the list is fetched when the server is
// ready, refreshed after each action, and by the page while it is open.
import type { CronJob } from "../proto/CronJob";
import type { Overlap } from "../proto/Overlap";
import type { TaskInfo } from "../proto/TaskInfo";
import type { RpcClient } from "../rpc/client";

/** What `cron.update` asks, `id` aside: all that can change. */
export interface CronChange {
  schedule: string;
  prompt: string;
  conversation?: string;
  /** A new conversation at each run, with this title. */
  title?: string;
  catch_up: boolean;
  on_overlap: Overlap;
}

/** What `cron.add` asks. */
export interface CronDraft extends Partial<CronChange> {
  bot: string;
  name: string;
  schedule: string;
  prompt: string;
}

export class CronStore {
  list = $state.raw<CronJob[]>([]);
  /** False until a `cron.list` answered: an empty list is then really empty. */
  loaded = $state(false);

  /** The cron tickets of each conversation a job writes in, the newest first. */
  tickets = $state.raw(new Map<number, TaskInfo[]>());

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

  /** The jobs, then the tickets of their conversations: the data of the page. */
  async load() {
    await this.refresh();
    const ids = [...new Set(this.list.flatMap((job) => job.conversation ?? []))];
    const lists = await Promise.all(
      ids.map(async (conversation): Promise<[number, TaskInfo[]]> => {
        const all = await this.client.call("task.list", { conversation });
        return [conversation, all.filter((task) => task.kind === "cron").sort((a, b) => b.id - a.id)];
      }),
    );
    this.tickets = new Map(lists);
  }

  /**
   * The runs known to be of this job, the newest first. A ticket does not name
   * its job: in a conversation it shares, only its last run is sure.
   */
  runs(job: CronJob): TaskInfo[] {
    const all = this.tickets.get(job.conversation ?? 0) ?? [];
    return job.dedicated ? all : all.filter((task) => task.id === job.last_ticket);
  }

  async update(id: string, change: CronChange) {
    await this.client.call("cron.update", { id, ...change });
    await this.refresh();
  }

  async stop(task: TaskInfo) {
    await this.client.call("task.stop", { conversation: task.conversation, id: task.id });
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
    this.tickets = new Map();
    this.loaded = false;
  }
}
