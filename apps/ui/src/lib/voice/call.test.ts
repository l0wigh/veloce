import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { VoiceCall } from "./call.svelte";
import { CallError, type Ears, type EarsEvents, type Mouth, type MouthEvents, type Seen } from "./types";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const quiet: Seen = { connected: true, loaded: 1, running: false, turn: null, tool: false, waiting: null };
const settle = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};

async function setup(started = true, more: { ptt?: boolean; pttChanged?: (on: boolean) => void; reconnect?: () => void } = {}) {
  let hear!: EarsEvents;
  let voice!: MouthEvents;
  const ears = {
    start: vi.fn(async (on: EarsEvents) => void (hear = on)),
    setMuted: vi.fn(), setGuarded: vi.fn(), setPtt: vi.fn(),
    press: vi.fn(), release: vi.fn(), stop: vi.fn(),
  } satisfies Ears;
  const said: string[] = [];
  const mouth = {
    start: vi.fn((on: MouthEvents) => void (voice = on)),
    say: vi.fn((s: string) => void said.push(s)),
    pause: vi.fn(), resume: vi.fn(), stop: vi.fn(), close: vi.fn(),
  } satisfies Mouth;
  const send = vi.fn(async (_: string) => {});
  const cancel = vi.fn(async () => {});
  const failed = vi.fn();
  const call = new VoiceCall({
    conversation: 7, ears, mouth, send, cancel, failed,
    words: { permission: "J'attends ton accord.", question: "J'ai une question." },
    ...more,
  });
  if (started) {
    call.follow(quiet);
    await call.start();
  }
  return { call, ears, mouth, said, send, cancel, failed, hear: () => hear, voice: () => voice };
}

/** The human says something, from the first word to the text. */
async function speak(hear: EarsEvents, text: string) {
  hear.speechStart();
  hear.speechEnd();
  hear.heard(text);
  await settle();
}
const turn = (key: string, text: string, done = false): Seen => ({
  ...quiet, running: !done, turn: { key, text, done },
});

describe("VoiceCall", () => {
  it("goes through a whole exchange", async () => {
    const { call, said, send, hear, voice, ears } = await setup(false);
    call.follow(quiet);
    const start = call.start();
    expect(call.state).toBe("connecting");
    await start;
    expect([call.state, call.conversation, call.canInterrupt]).toEqual(["listening", 7, false]);
    hear().level(0.4);
    expect(call.userLevel).toBe(0.4);
    hear().speechStart();
    expect(call.state).toBe("user_speaking");
    hear().speechEnd();
    expect(call.state).toBe("transcribing");
    hear().heard("Où en est-on ?");
    await settle();
    expect(send).toHaveBeenCalledWith("Où en est-on ?");
    // The server has not said yet that the turn runs.
    expect(call.state).toBe("thinking");
    expect(call.canInterrupt).toBe(true);
    call.follow({ ...quiet, running: true });
    expect(call.state).toBe("thinking");
    call.follow(turn("t1", "Tout est prêt. Il re"));
    expect(said).toEqual(["Tout est prêt."]);
    voice().speaking(true);
    voice().level(0.7);
    expect([call.state, call.botLevel]).toEqual(["bot_speaking", 0.7]);
    expect(ears.setGuarded).toHaveBeenLastCalledWith(true);
    call.follow({ ...turn("t1", "Tout est prêt. Il reste un test"), tool: false });
    call.follow(turn("t1", "Tout est prêt. Il reste un test", true));
    expect(said).toEqual(["Tout est prêt.", "Il reste un test"]);
    // Written, but still heard.
    expect(call.state).toBe("bot_speaking");
    voice().speaking(false);
    expect([call.state, call.botLevel, call.canInterrupt]).toEqual(["listening", 0, false]);
    expect(ears.setGuarded).toHaveBeenLastCalledWith(false);
  });

  it("does not read what was written before the call", async () => {
    const { call, said } = await setup(false);
    call.follow(turn("old", "Une vieille réponse.", true));
    await call.start();
    call.follow(turn("old", "Une vieille réponse.", true));
    expect(said).toEqual([]);
    call.follow(turn("new", "Une nouvelle.", true));
    expect(said).toEqual(["Une nouvelle."]);
  });

  it("joins a turn under way from where it stands", async () => {
    const { call, said } = await setup(false);
    call.follow(turn("t", "Déjà écrit. En cou"));
    await call.start();
    expect(call.state).toBe("thinking");
    call.follow(turn("t", "Déjà écrit. En cours. Et la suite.", true));
    expect(said.join(" ")).not.toContain("Déjà");
    expect(said.at(-1)).toBe("Et la suite.");
  });

  it("does not say again a turn whose view was loaded again", async () => {
    const { call, said } = await setup();
    call.follow(turn("a", "Un. Deux. Tr"));
    call.follow({ ...quiet, connected: false });
    // Same reply, under another key, a little longer.
    call.follow({ ...turn("b", "Un. Deux. Trois. Quatre.", true), loaded: 2 });
    expect(said).toEqual(["Un.", "Deux.", "Trois.", "Quatre."]);
  });

  // The connection is back before the conversation is loaded again.
  const back = (call: VoiceCall, last: Seen) => {
    call.follow({ ...last, connected: false });
    call.follow(last);
  };

  it("does not say again a reply that was over when the connection was lost", async () => {
    const { call, said } = await setup();
    const last = turn("a", "Un. Deux.", true);
    call.follow(last);
    back(call, last);
    call.follow({ ...turn("b", "Un. Deux.", true), loaded: 2 });
    expect(said).toEqual(["Un.", "Deux."]);
    // The next one is said, even under a key already seen.
    call.follow({ ...turn("a", "Trois.", true), loaded: 2 });
    expect(said).toEqual(["Un.", "Deux.", "Trois."]);
  });

  it("goes on with a running reply, whose events come after the history", async () => {
    const { call, said } = await setup(false);
    call.follow(turn("a", "Ancienne.", true));
    await call.start();
    const last = turn("b", "Un. Deux. Tr");
    call.follow(last);
    back(call, last);
    call.follow({ ...turn("c", "Ancienne.", true), running: true, loaded: 2 });
    for (const text of ["", "Un. ", "Un. Deux. Trois. ", "Un. Deux. Trois. Quatre. Cinq"]) {
      call.follow({ ...turn("d", text), loaded: 2 });
    }
    expect(said).toEqual(["Un.", "Deux.", "Trois.", "Quatre."]);
    call.end();
  });

  it("says what came during the absence only if the human waited for it", async () => {
    for (const asked of [false, true]) {
      const { call, said, hear } = await setup();
      const last = turn("a", "Un.", true);
      call.follow(last);
      if (asked) await speak(hear(), "Et ensuite ?");
      back(call, last);
      call.follow({ ...turn("b", "La suite. Elle est là.", true), loaded: 2 });
      expect(said).toEqual(asked ? ["Un.", "La suite.", "Elle est là."] : ["Un."]);
      call.follow({ ...turn("c", "Encore.", true), loaded: 2 });
      expect(said.at(-1)).toBe("Encore.");
    }
  });

  it("shows the tools, and says once that it waits for the human", async () => {
    const { call, said } = await setup();
    call.follow({ ...turn("t", "Je lance."), tool: true });
    expect(call.state).toBe("tool");
    expect(said).toEqual(["Je lance."]);
    const waiting: Seen = { ...turn("t", "Je lance."), tool: true, waiting: { id: "c1", kind: "permission" } };
    call.follow(waiting);
    call.follow({ ...waiting });
    expect(said).toEqual(["Je lance.", "J'attends ton accord."]);
    call.follow({ ...waiting, waiting: { id: "c2", kind: "question" } });
    expect(said.at(-1)).toBe("J'ai une question.");
    call.follow(turn("t", "Je lance.\n\nC'est fait.", true));
    expect(said.at(-1)).toBe("C'est fait.");
  });

  it("says whole sentences while a bot called on waits for the human", async () => {
    const { call, said } = await setup();
    const waiting: Seen["waiting"] = { id: "c1", kind: "permission" };
    call.follow({ ...turn("t", "Je continue pen"), waiting });
    call.follow({ ...turn("t", "Je continue pendant ce te"), waiting });
    call.follow({ ...turn("t", "Je continue pendant ce temps. Voi"), waiting });
    expect(said).toEqual(["J'attends ton accord.", "Je continue pendant ce temps."]);
  });

  it("reconnects at once when asked, and only without a connection", async () => {
    const reconnect = vi.fn();
    const { call } = await setup(true, { reconnect });
    call.retry();
    expect(reconnect).not.toHaveBeenCalled();
    call.follow({ ...quiet, connected: false });
    expect(call.problem).toBe("disconnected");
    call.retry();
    expect(reconnect).toHaveBeenCalledTimes(1);
  });

  it("lets the human cut in", async () => {
    const { call, said, send, mouth, cancel, hear, voice } = await setup();
    call.follow(turn("t", "Une longue. Rép"));
    voice().speaking(true);
    hear().speechStart();
    expect(mouth.pause).toHaveBeenCalledTimes(1);
    expect(call.state).toBe("user_speaking");
    // Still written meanwhile: kept for later, if it was only a noise.
    call.follow(turn("t", "Une longue. Réponse. Encore"));
    hear().speechEnd();
    hear().heard("");
    await settle();
    expect(mouth.resume).toHaveBeenCalledTimes(1);
    expect(mouth.stop).not.toHaveBeenCalled();
    expect(call.state).toBe("bot_speaking");
    expect(said).toEqual(["Une longue.", "Réponse."]);
    // A real sentence: the rest of the reply is not said, the bot goes on working.
    await speak(hear(), "Attends");
    expect(mouth.stop).toHaveBeenCalledTimes(1);
    expect(send).toHaveBeenCalledWith("Attends");
    expect(cancel).not.toHaveBeenCalled();
    voice().speaking(false);
    call.follow(turn("t", "Une longue. Réponse. Encore un peu.", true));
    expect(said).toEqual(["Une longue.", "Réponse."]);
    call.follow(turn("u", "D'accord.", true));
    expect(said.at(-1)).toBe("D'accord.");
  });

  it("speaks again once the bot has read what cut it", async () => {
    const { call, said, hear } = await setup();
    call.follow(turn("t", "Je lance. Je reg"));
    await speak(hear(), "Et le volume ?");
    call.follow(turn("t", "Je lance. Je regarde encore. Puis"));
    expect(said).toEqual(["Je lance."]);
    // The same turn, whose next part is written below the message.
    call.follow(turn("t2", "Je lance. Je regarde encore. Puis\n\n"));
    call.follow(turn("t2", "Je lance. Je regarde encore. Puis\n\nLe volume est bon.", true));
    expect(said).toEqual(["Je lance.", "Le volume est bon."]);
  });

  it("stays silent when the connection comes back, if it was cut", async () => {
    const { call, said, hear } = await setup();
    call.follow(turn("t", "Un. Deux"));
    await speak(hear(), "Attends");
    call.follow({ ...quiet, connected: false });
    call.follow({ ...turn("again", "Un. Deux. Trois.", true), loaded: 2 });
    expect(said).toEqual(["Un."]);
  });

  it("says the last sentence without waiting for what the bot does next", async () => {
    const { call, said } = await setup();
    call.follow(turn("t", "Je regarde. Je te dis"));
    // Slow, but not over.
    vi.advanceTimersByTime(5000);
    expect(said).toEqual(["Je regarde."]);
    call.follow(turn("t", "Je regarde. Je te dis tout."));
    vi.advanceTimersByTime(500);
    expect(said).toEqual(["Je regarde."]);
    // Told again without a new word: the wait does not start over.
    call.follow(turn("t", "Je regarde. Je te dis tout."));
    vi.advanceTimersByTime(300);
    expect(said).toEqual(["Je regarde.", "Je te dis tout."]);
    call.follow({ ...turn("t", "Je regarde. Je te dis tout.\n\n"), tool: true });
    call.follow(turn("t", "Je regarde. Je te dis tout.\n\nVoilà.", true));
    expect(said).toEqual(["Je regarde.", "Je te dis tout.", "Voilà."]);
    call.end();
  });

  it("says nothing late once it was cut or left", async () => {
    const { call, said, hear } = await setup();
    call.follow(turn("t", "Un."));
    await speak(hear(), "Attends");
    vi.advanceTimersByTime(2000);
    call.follow(turn("u", "Deux."));
    call.end();
    vi.advanceTimersByTime(2000);
    expect(said).toEqual([]);
  });

  it("interrupts the bot", async () => {
    const { call, said, mouth, cancel, voice } = await setup();
    // Nothing to interrupt.
    call.interrupt();
    expect(cancel).not.toHaveBeenCalled();
    call.follow(turn("t", "Un. De"));
    voice().speaking(true);
    call.interrupt();
    expect(mouth.stop).toHaveBeenCalledTimes(1);
    expect(cancel).toHaveBeenCalledTimes(1);
    voice().speaking(false);
    call.follow(turn("t", "Un. Deux. Trois.", true));
    expect(said).toEqual(["Un."]);
    expect(call.state).toBe("listening");
    // Written already, still heard: only the voice stops.
    call.follow(turn("u", "Quatre.", true));
    voice().speaking(true);
    call.interrupt();
    expect(mouth.stop).toHaveBeenCalledTimes(2);
    expect(cancel).toHaveBeenCalledTimes(1);
  });

  it("mutes the microphone, not the bot", async () => {
    const { call, ears, voice } = await setup();
    call.toggleMute();
    expect([call.muted, call.state]).toEqual([true, "muted"]);
    expect(ears.setMuted).toHaveBeenLastCalledWith(true);
    voice().speaking(true);
    expect(call.state).toBe("bot_speaking");
    voice().speaking(false);
    call.toggleMute();
    expect([call.muted, call.state]).toEqual([false, "listening"]);
    expect(ears.setMuted).toHaveBeenLastCalledWith(false);
  });

  it("holds to talk", async () => {
    const { call, ears, hear } = await setup();
    // Not on: the button does nothing.
    call.press();
    expect(ears.press).not.toHaveBeenCalled();
    call.togglePtt();
    expect(ears.setPtt).toHaveBeenLastCalledWith(true);
    expect([call.ptt, call.pttState]).toEqual([true, "idle"]);
    call.press();
    call.press();
    expect(ears.press).toHaveBeenCalledTimes(1);
    expect(call.pttState).toBe("held");
    hear().speechStart();
    call.release();
    call.release();
    expect(ears.release).toHaveBeenCalledTimes(1);
    expect(call.pttState).toBe("sending");
    hear().speechEnd();
    hear().heard("Bonjour");
    await settle();
    expect(call.pttState).toBe("idle");
    call.press();
    call.togglePtt();
    // Turned off while held.
    expect(ears.release).toHaveBeenCalledTimes(2);
    expect([call.ptt, call.pttState]).toEqual([false, "idle"]);
    expect(ears.setPtt).toHaveBeenLastCalledWith(false);
  });

  it("does not cut the bot for a button only touched", async () => {
    const { call, mouth, hear } = await setup();
    call.togglePtt();
    call.press();
    hear().speechStart();
    vi.advanceTimersByTime(200);
    call.release();
    hear().speechEnd();
    hear().heard("");
    vi.advanceTimersByTime(1000);
    expect(mouth.pause).not.toHaveBeenCalled();
    call.press();
    hear().speechStart();
    vi.advanceTimersByTime(300);
    expect(mouth.pause).toHaveBeenCalledTimes(1);
    call.end();
  });

  it("begins in the mode it was left in", async () => {
    const pttChanged = vi.fn();
    const { call, ears } = await setup(true, { ptt: true, pttChanged });
    expect(call.ptt).toBe(true);
    expect(ears.setPtt).toHaveBeenLastCalledWith(true);
    call.togglePtt();
    expect(pttChanged).toHaveBeenLastCalledWith(false);
  });

  it("tells that the microphone is refused, and tries again", async () => {
    const { call, ears } = await setup(false);
    call.follow(quiet);
    ears.start.mockRejectedValueOnce(new CallError("mic_denied"));
    await call.start();
    expect([call.state, call.problem]).toEqual(["error", "mic_denied"]);
    call.retry();
    await settle();
    expect(ears.start).toHaveBeenCalledTimes(2);
    expect([call.state, call.problem]).toEqual(["listening", null]);
  });

  it("tells that an engine is broken, and goes on after it", async () => {
    const { call, mouth, hear, voice, ears } = await setup();
    hear().speechStart();
    hear().speechEnd();
    hear().failed("engine_broken", "boom");
    expect([call.state, call.problem, call.detail]).toEqual(["error", "engine_broken", "boom"]);
    // The microphone is still open: no need to ask for it again.
    call.retry();
    await settle();
    expect(ears.start).toHaveBeenCalledTimes(1);
    expect([call.state, call.problem, call.detail]).toEqual(["listening", null, ""]);
    call.follow(turn("t", "Un. De"));
    voice().failed("engine_broken", "aïe");
    expect(call.state).toBe("error");
    // The reply is still written, and not said.
    mouth.say.mockClear();
    call.follow(turn("t", "Un. Deux. Trois.", true));
    expect(mouth.say).not.toHaveBeenCalled();
    // Speaking again is trying again.
    await speak(hear(), "Encore");
    expect(call.problem).toBeNull();
    call.follow(turn("u", "Oui.", true));
    expect(mouth.say).toHaveBeenLastCalledWith("Oui.");
  });

  it("waits for a lost connection", async () => {
    const { call } = await setup();
    call.follow({ ...quiet, connected: false });
    expect([call.state, call.problem]).toEqual(["error", "disconnected"]);
    call.follow(quiet);
    expect([call.state, call.problem]).toEqual(["listening", null]);
  });

  it("does not think for ever about a message that did not leave", async () => {
    const { call, send, failed, hear } = await setup();
    const error = new Error("refused");
    send.mockRejectedValueOnce(error);
    await speak(hear(), "Bonjour");
    expect(failed).toHaveBeenCalledWith(error);
    expect(call.state).toBe("listening");
  });

  it("counts the time, and ends without stopping the bot", async () => {
    const { call, ears, mouth, cancel, hear, send } = await setup();
    vi.advanceTimersByTime(65_000);
    expect(call.seconds).toBe(65);
    call.follow(turn("t", "Un. De"));
    call.end();
    call.end();
    expect(ears.stop).toHaveBeenCalledTimes(1);
    expect(mouth.close).toHaveBeenCalledTimes(1);
    expect(cancel).not.toHaveBeenCalled();
    vi.advanceTimersByTime(5000);
    expect(call.seconds).toBe(65);
    // Too late.
    hear().heard("Encore là ?");
    call.follow(turn("t", "Un. Deux. Trois.", true));
    await settle();
    expect(send).not.toHaveBeenCalled();
    expect(mouth.say).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("gives everything back if it ends while starting", async () => {
    const { call, ears, mouth } = await setup(false);
    let opened: () => void = () => {};
    ears.start.mockImplementationOnce(() => new Promise<undefined>((done) => (opened = () => done(undefined))));
    call.follow(quiet);
    const start = call.start();
    call.end();
    opened();
    await start;
    expect(ears.stop).toHaveBeenCalled();
    expect(mouth.close).toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);
  });
});
