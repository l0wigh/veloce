// The installation of the program of a subscription: its lines come as
// notifications; a missed end is read back from `providers.status`.
import type { ProviderStatus } from "../../../lib/proto/ProviderStatus";
import type { RpcClient } from "../../../lib/rpc/client";
import { DISCONNECTED, RpcError } from "../../../lib/rpc/client";
import { errorText } from "../../../lib/ui/toast.svelte";
import { keepLines } from "../../settings/helpers";

const EVERY = 3000;

export class Installer {
  running = $state(false);
  /** The last installation here succeeded: the status may not say it yet. */
  done = $state(false);
  log = $state.raw<string[]>([]);
  /** Set when the last installation failed; `detail` may be empty. */
  failed = $state.raw<{ detail: string } | null>(null);

  private timer: ReturnType<typeof setTimeout> | undefined;
  private off: () => void;
  /** Moves on at each installation and each end. */
  private turn = 0;
  private disposed = false;

  constructor(
    private readonly client: Pick<RpcClient, "call" | "onNotification">,
    private readonly provider: string,
    /** The installation ended: read the providers again. */
    private readonly ended: () => void = () => {},
  ) {
    this.off = client.onNotification((n) => {
      if (n.method !== "providers.install" || n.params.provider !== provider) return;
      if (n.params.phase === "line") {
        this.running = true;
        this.log = keepLines(this.log, n.params.text);
      } else {
        this.end(n.params.phase === "done" ? null : { detail: n.params.text });
      }
    });
  }

  /** Only on a key press of the person. */
  async install() {
    if (this.running) return;
    this.running = true;
    this.done = false;
    this.failed = null;
    this.log = [];
    const turn = ++this.turn;
    try {
      await this.client.call("providers.install", { provider: this.provider });
    } catch (e) {
      // The answer was lost, not necessarily the order: ask where it stands.
      if (!(e instanceof RpcError && e.code === DISCONNECTED)) {
        if (turn === this.turn) this.end({ detail: errorText(e) });
        return;
      }
    }
    if (turn === this.turn) this.watch();
  }

  /** An installation already running when the page was opened. */
  follow() {
    if (this.running) return;
    this.running = true;
    this.failed = null;
    this.turn++;
    this.watch();
  }

  dispose() {
    this.disposed = true;
    clearTimeout(this.timer);
    this.off();
  }

  private watch() {
    if (this.disposed) return;
    clearTimeout(this.timer);
    const turn = this.turn;
    this.timer = setTimeout(async () => {
      let status: ProviderStatus | undefined;
      try {
        const all = await this.client.call("providers.status");
        status = all.find((s) => s.name === this.provider);
      } catch {
        // Cut off: the next turn asks again.
      }
      if (turn !== this.turn || this.disposed) return;
      if (!status || status.installing) return this.watch();
      this.end(status.installed ? null : { detail: "" });
    }, EVERY);
  }

  private end(failed: { detail: string } | null) {
    this.turn++;
    clearTimeout(this.timer);
    this.running = false;
    this.done = !failed;
    this.failed = failed;
    this.ended();
  }
}
