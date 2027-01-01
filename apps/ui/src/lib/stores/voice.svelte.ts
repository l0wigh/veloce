// The voice of this server, and the call under way.
import { prefs } from "./prefs.svelte";
import type { VoicePackage } from "../proto/VoicePackage";
import type { VoiceSide } from "../proto/VoiceSide";
import type { VoiceStatus } from "../proto/VoiceStatus";
import type { RpcClient } from "../rpc/client";
import { VoiceCall } from "../voice/call.svelte";
import { keepAwake, openEars, openMouth, watchAway } from "../voice/open";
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
  /** Counts the calls asked for and ended: one that waited may come too late. */
  private turn = 0;
  /** Name of the call under way, and whether the server told it to all. */
  private name = "";
  private told = false;

  constructor(
    private readonly client: RpcClient,
    private readonly chats: ChatStore,
    private readonly say: { failed(e: unknown): void; words(): { permission: string; question: string } },
  ) {
    client.onNotification((n) => {
      if (n.method === "voice") this.status = n.params;
      else if (n.method === "voice.call") this.began(n.params.call);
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

  async sample(sentence: string, voice?: string) {
    if (!this.status) return;
    const mouth = openMouth(this.status, { voice });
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
    const turn = this.turn;
    this.refused = null;
    let call: VoiceCall;
    try {
      // Before any wait: the click only counts for a moment.
      if (!this.status) await this.load();
      // Asked again or left meanwhile: two calls would both listen, and one could not be ended.
      if (turn !== this.turn) return;
      if (!this.status) throw new CallError("disconnected");
      const ears = openEars(this.status);
      const mouth = openMouth(this.status, { bot: this.chats.views[conversation]?.conversation?.bot });
      call = new VoiceCall({
        conversation,
        ears,
        mouth,
        send: (text) => this.chats.say(conversation, text),
        cancel: () => this.chats.cancel(conversation),
        failed: this.say.failed,
        words: this.say.words(),
        ptt: prefs.voicePtt,
        pttChanged: (on) => void (prefs.voicePtt = on),
        reconnect: () => this.client.wake(),
        ended: () => this.over(call),
      });
    } catch (e) {
      this.refused = { conversation, problem: e instanceof CallError ? e.problem : "engine_broken" };
      return;
    }
    // What is written already is not to be said.
    call.follow(seen(this.chats.views[conversation], true));
    this.call = call;
    const sleep = keepAwake();
    // The microphone does not listen behind another application.
    let ours = false;
    const unwatch = watchAway((away) => {
      // What the human muted is left to them.
      if (away ? !call.muted : ours && call.muted) call.toggleMute();
      else away = false;
      ours = away;
    });
    this.awake = () => (sleep(), unwatch());
    // Without it, the first sentence only waits a little longer.
    // Not `randomUUID`: over plain HTTP it does not exist, and the call would
    // stop here instead of saying that the microphone is refused.
    this.name = Array.from(crypto.getRandomValues(new Uint32Array(4)), (n) => n.toString(16)).join("-");
    this.told = false;
    this.client.call("voice.warm", { call: this.name }).catch(() => {});
    await call.start();
  }

  end() {
    this.turn++;
    this.call?.end();
  }

  /** The last call begun, on any device, is the only one. */
  private began(name: string) {
    const call = this.call;
    if (!call) return;
    // What was told before our own name began before us.
    if (name === this.name) this.told = true;
    else if (this.told) {
      this.end();
      this.refused = { conversation: call.conversation, problem: "elsewhere" };
    }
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
