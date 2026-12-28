// One sign-in to a subscription, followed by asking `signin.get` about every
// second, one call at a time. Its `id` is kept for the tab: a page that the
// phone reloads takes the sign-in up again instead of starting another.
import type { SignIn } from "../../../lib/proto/SignIn";
import type { SignInStep } from "../../../lib/proto/SignInStep";
import { DISCONNECTED, RpcError, type RpcClient } from "../../../lib/rpc/client";
import { errorText } from "../../../lib/ui/toast.svelte";

const EVERY = 1000;
const KEY = "veloce.setup.signin";

export type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">;

function tabStore(): Store | undefined {
  try {
    return sessionStorage;
  } catch {
    return undefined;
  }
}

const lost = (e: unknown) => e instanceof RpcError && e.code === DISCONNECTED;

export class SignInFlow {
  /** `null`: nothing under way. */
  step = $state.raw<SignInStep | null>(null);
  /** The server does not know this sign-in any more. */
  over = $state(false);
  starting = $state(false);
  sending = $state(false);
  /** Why the last call failed. */
  error = $state("");

  private id = "";
  private timer: ReturnType<typeof setTimeout> | undefined;
  private polling = false;
  /** Set until the first answer about a sign-in found again. */
  private resumed = false;
  private disposed = false;
  /** Moves on when an answer asked before must not be applied. */
  private turn = 0;

  constructor(
    private readonly client: Pick<RpcClient, "call">,
    private readonly provider: string,
    private readonly on: { done?: () => void; programMissing?: () => void; over?: () => void } = {},
    private readonly store: Store | undefined = tabStore(),
  ) {}

  /** A sign-in that has not ended. */
  get active(): boolean {
    const phase = this.step?.phase;
    return !this.over && !!phase && phase !== "done" && phase !== "failed";
  }

  /** Takes up the sign-in of a page that was reloaded. */
  resume() {
    let kept: { provider?: unknown; id?: unknown } = {};
    try {
      kept = JSON.parse(this.store?.getItem(KEY) ?? "{}") ?? {};
    } catch {
      // Unreadable: nothing to take up.
    }
    if (kept.provider !== this.provider || typeof kept.id !== "string" || this.id) return;
    this.id = kept.id;
    this.resumed = true;
    this.step = { phase: "starting" };
    this.schedule(0);
  }

  /** Only on a key press of the person. */
  async start() {
    if (this.starting || this.active) return;
    this.starting = true;
    this.error = "";
    this.over = false;
    this.step = null;
    const turn = ++this.turn;
    try {
      const begun = await this.client.call("signin.start", { provider: this.provider });
      if (turn !== this.turn) {
        this.cancel(begun.id);
        return;
      }
      this.id = begun.id;
      this.resumed = false;
      this.remember();
      this.apply(begun);
    } catch (e) {
      if (turn === this.turn) this.error = errorText(e);
    } finally {
      this.starting = false;
    }
  }

  /** The code shown by the page of Claude. */
  async code(code: string) {
    const typed = code.trim();
    if (this.sending || !typed || !this.active) return;
    this.sending = true;
    this.error = "";
    const turn = ++this.turn;
    try {
      const seen = await this.client.call("signin.code", { id: this.id, code: typed });
      if (turn === this.turn) this.apply(seen);
    } catch (e) {
      // Refused or lost: the next answer of `signin.get` says where it stands.
      if (turn === this.turn) this.error = errorText(e);
    } finally {
      this.sending = false;
    }
  }

  /** Leaving the screen. */
  dispose() {
    if (this.disposed) return;
    this.disposed = true;
    this.turn++;
    clearTimeout(this.timer);
    if (this.id && this.active) this.cancel(this.id);
    this.forget();
  }

  private apply(seen: SignIn) {
    let step = seen.step;
    // Only an https page is ever offered as a link.
    if (step.phase === "waiting" && !step.url.startsWith("https://")) {
      this.cancel(this.id);
      step = { phase: "failed", reason: "broken", detail: null };
    }
    this.step = step;
    if (step.phase !== "done" && step.phase !== "failed") return this.schedule(EVERY);
    clearTimeout(this.timer);
    this.timer = undefined;
    this.forget();
    if (step.phase === "done") this.on.done?.();
    else if (step.reason === "program_missing") this.on.programMissing?.();
  }

  private schedule(delay: number) {
    if (this.disposed || this.polling || this.timer !== undefined) return;
    this.timer = setTimeout(() => void this.poll(), delay);
  }

  private async poll() {
    this.timer = undefined;
    if (!this.active) return;
    this.polling = true;
    const turn = this.turn;
    const id = this.id;
    let seen: SignIn | undefined;
    let failure: unknown;
    try {
      seen = await this.client.call("signin.get", { id });
    } catch (e) {
      failure = e;
    }
    this.polling = false;
    if (this.disposed) return;
    // Another call or another sign-in since: this answer is old.
    if (turn !== this.turn || id !== this.id) return this.schedule(EVERY);
    if (seen && seen.provider === this.provider) {
      this.resumed = false;
      this.apply(seen);
    } else if (!seen && lost(failure)) {
      this.schedule(EVERY);
    } else {
      // Found again but gone: as if there had been none.
      if (this.resumed) this.step = null;
      else {
        this.over = true;
        // Replaced by another page, that may have signed in.
        this.on.over?.();
      }
      this.resumed = false;
      this.forget();
    }
  }

  private cancel(id: string) {
    void this.client.call("signin.cancel", { id }).catch(() => {});
  }

  private remember() {
    try {
      this.store?.setItem(KEY, JSON.stringify({ provider: this.provider, id: this.id }));
    } catch {
      // Private browsing: a reload starts over.
    }
  }

  private forget() {
    try {
      this.store?.removeItem(KEY);
    } catch {
      // Nothing was kept.
    }
  }
}
