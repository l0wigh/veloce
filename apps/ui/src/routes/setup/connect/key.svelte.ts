// The API key being typed: checked, then stored. Kept in memory only.
import type { RpcClient } from "../../../lib/rpc/client";
import { errorText } from "../../../lib/ui/toast.svelte";

export type KeyPhase =
  | "idle"
  | "checking"
  | "refused"
  | "unreachable"
  /** Neither good nor bad: may be stored as it is. */
  | "unknown"
  | "saving"
  | "saved";

export class KeyForm {
  key = $state("");
  phase = $state<KeyPhase>("idle");
  error = $state("");
  detail = $state("");
  /** The server said the key is good, before it was stored. */
  verified = $state(false);
  /** Moves on at each edit and on leaving: a late answer is then ignored. */
  private turn = 0;

  constructor(
    private readonly client: Pick<RpcClient, "call">,
    private readonly provider: string,
    private readonly canCheck: () => boolean,
  ) {}

  get busy(): boolean {
    return this.phase === "checking" || this.phase === "saving";
  }

  edit(key: string) {
    if (key === this.key) return;
    this.turn++;
    this.key = key;
    this.phase = "idle";
    this.error = this.detail = "";
  }

  /** "Check and connect". */
  async submit() {
    const key = this.key.trim();
    if (this.busy || !key) return;
    this.error = this.detail = "";
    this.verified = false;
    if (!this.canCheck()) {
      this.phase = "unknown";
      return;
    }
    this.phase = "checking";
    const turn = ++this.turn;
    try {
      const check = await this.client.call("provider.check_key", { provider: this.provider, key });
      if (turn !== this.turn) return;
      if (check.verdict === "valid") {
        this.verified = true;
        await this.store(key, "idle");
      } else {
        this.phase = check.verdict;
        this.detail = check.detail ?? "";
      }
    } catch (e) {
      if (turn !== this.turn) return;
      this.phase = "idle";
      this.error = errorText(e);
    }
  }

  /** "Save and continue", for a key that could not be checked. `true` once stored. */
  async saveUnchecked(): Promise<boolean> {
    const key = this.key.trim();
    if (this.phase !== "unknown" || !key) return false;
    return this.store(key, "unknown");
  }

  private async store(key: string, after: "idle" | "unknown"): Promise<boolean> {
    this.phase = "saving";
    this.error = "";
    const turn = ++this.turn;
    try {
      await this.client.call("provider.set_key", { provider: this.provider, key });
    } catch (e) {
      if (turn === this.turn) {
        this.phase = after;
        this.error = errorText(e);
      }
      return false;
    }
    if (turn !== this.turn) return false;
    this.key = "";
    this.phase = "saved";
    return true;
  }

  dispose() {
    this.turn++;
    this.key = "";
  }
}
