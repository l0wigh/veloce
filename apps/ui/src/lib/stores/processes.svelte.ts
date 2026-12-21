// The processes that outlive turns: one list, the same in every window.
// Only the running ones are kept: a finished process is gone from the screen.
import type { ProcessInfo } from "../proto/ProcessInfo";
import type { RpcClient } from "../rpc/client";

export class ProcessStore {
  list = $state.raw<ProcessInfo[]>([]);
  running = $derived(this.list.length);

  constructor(private readonly client: RpcClient) {
    client.onNotification((n) => {
      if (n.method === "processes") this.keepRunning(n.params.processes);
    });
    client.onReady(() => {
      if (client.can("process.list")) void this.refresh().catch(() => {});
      else this.list = [];
    });
  }

  private keepRunning(all: ProcessInfo[]) {
    this.list = all.filter((p) => p.state === "running");
  }

  private async refresh() {
    this.keepRunning(await this.client.call("process.list"));
  }

  output(process: number) {
    return this.client.call("process.output", { process });
  }

  stop(process: number) {
    return this.client.call("process.stop", { process });
  }

  clear() {
    this.list = [];
  }
}
