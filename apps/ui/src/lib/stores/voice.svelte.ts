// The voice of this server, and the call under way.
import type { VoicePackage } from "../proto/VoicePackage";
import type { VoiceSide } from "../proto/VoiceSide";
import type { VoiceStatus } from "../proto/VoiceStatus";
import type { RpcClient } from "../rpc/client";
import { VoiceCall } from "../voice/call.svelte";
import { keepAwake, openEars, openMouth } from "../voice/open";
import { seen } from "../voice/seen";
import { CallError, type CallProblem, type VoiceControl } from "../voice/types";
import type { ChatStore } from "./chats.svelte";

export class VoiceStore implements VoiceControl {
  status = $state.raw<VoiceStatus | null>(null);
  failed = $state("");
  call = $state.raw<VoiceCall | null>(null);
  /** Why a call could not begin, and in which conversation. */
  refused = $state.raw<{ conversation: number; problem: CallProblem } | null>(null);
  private awake: (() => void) | undefined;

  constructor(
    private readonly client: RpcClient,
    private readonly chats: ChatStore,
    private readonly say: { failed(e: unknown): void; words(): { permission: string; question: string } },
  ) {
    client.onNotification((n) => {
      if (n.method === "voice") this.status = n.params;
    });
    client.onReady(() => {
      // Another server may have other engines.
      if (this.status) void this.load();
    });
  }

  async load() {
    try {
      this.status = await this.client.call("voice.status");
      this.failed = "";
    } catch (e) {
      this.failed = (e as Error).message;
    }
  }
  async set(change: { input?: VoiceSide; output?: VoiceSide }) {
    this.status = await this.client.call("voice.set", change);
  }
  async install(id: VoicePackage) {
    this.status = await this.client.call("voice.install", { package: id });
  }
  async remove(id: VoicePackage) {
    this.status = await this.client.call("voice.remove", { package: id });
  }

  async sample(sentence: string) {
    if (!this.status) return;
    const mouth = openMouth(this.status);
    try {
      await new Promise<void>((done, failed) => {
        mouth.start({
          level: () => {},
          speaking: (on) => void (on || done()),
          failed: (problem, detail) => failed(new CallError(problem, detail)),
        });
        mouth.say(sentence);
      });
    } finally {
      mouth.close();
    }
  }

  /**
   * Turns the prompt of a conversation into a call. To be called from a click:
   * browsers only open the microphone and the sound then.
   */
  async begin(conversation: number) {
    this.end();
    this.refused = null;
    let call: VoiceCall;
    try {
      // Before any wait: the click only counts for a moment.
      if (!this.status) await this.load();
      if (!this.status) throw new CallError("disconnected");
      const ears = openEars(this.status);
      const mouth = openMouth(this.status);
      call = new VoiceCall({
        conversation,
        ears,
        mouth,
        send: (text) => this.chats.say(conversation, text),
        cancel: () => this.chats.cancel(conversation),
        failed: this.say.failed,
        words: this.say.words(),
        ended: () => this.over(call),
      });
    } catch (e) {
      this.refused = { conversation, problem: e instanceof CallError ? e.problem : "engine_broken" };
      return;
    }
    // What is written already is not to be said.
    call.follow(seen(this.chats.views[conversation], true));
    this.call = call;
    this.awake = keepAwake();
    // Without it, the first sentence only waits a little longer.
    this.client.call("voice.warm").catch(() => {});
    await call.start();
  }

  end() {
    this.call?.end();
  }

  private over(call: VoiceCall) {
    if (this.call !== call) return;
    this.call = null;
    this.awake?.();
    this.awake = undefined;
  }

  clear() {
    this.end();
    this.status = null;
    this.refused = null;
  }
}
