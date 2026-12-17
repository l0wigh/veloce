// The processes that outlive turns: one list, the same in every window.
import type { ProcessInfo } from "../proto/ProcessInfo";
import type { RpcClient } from "../rpc/client";

export class ProcessStore {
  list = $state.raw<ProcessInfo[]>([]);
  running = $derived(this.list.filter((p) => p.state === "running").length);

  constructor(private readonly client: RpcClient) {
    client.onNotification((n) => {
      if (n.method === "processes") this.list = n.params.processes;
    });
    client.onReady(() => {
      if (client.can("process.list")) void this.refresh().catch(() => {});
      else this.list = [];
    });
  }

  private async refresh() {
    this.list = await this.client.call("process.list");
  }

  output(process: number) {
    return this.client.call("process.output", { process });
  }

  stop(process: number) {
    return this.client.call("process.stop", { process });
  }

  restart(process: number) {
    return this.client.call("process.restart", { process });
  }

  forget(process: number) {
    return this.client.call("process.clear", { process });
  }

  clear() {
    this.list = [];
  }
}
