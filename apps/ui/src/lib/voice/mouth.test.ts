import { describe, expect, it, vi } from "vitest";
import { ServerMouth, type Player, type Sound } from "./mouth";
import { CallError } from "./types";

/** Speakers that play nothing: the test says when all was played. */
function fakePlayer() {
  const played: number[] = [];
  let drained: () => void = () => {};
  const player = {
    /** Samples already queued before this one, to be played after them. */
    play: vi.fn((samples: Float32Array, _rate: number) => void played.push(samples[0])),
    pause: vi.fn(),
    resume: vi.fn(),
    clear: vi.fn(() => void (played.length = 0)),
    close: vi.fn(),
    level: () => 0.5,
    ondrained: (fn: () => void) => void (drained = fn),
  } satisfies Player;
  return { player, played, drain: () => drained() };
}

/** 16-bit samples, all of one value. */
const pcm = (value: number, n = 4) => new Uint8Array(new Int16Array(n).fill(value * 32768).buffer);

function setup() {
  const asked: { text: string; signal: AbortSignal; give: (...pieces: Uint8Array[]) => void; end: () => void; fail: (e: unknown) => void }[] = [];
  const speak = vi.fn(
    (text: string, signal: AbortSignal) =>
      new Promise<Sound>((done, failed) => {
        let controller!: ReadableStreamDefaultController<Uint8Array>;
        const stream = new ReadableStream<Uint8Array>({ start: (c) => void (controller = c) });
        let given = false;
        asked.push({
          text,
          signal,
          give: (...pieces) => {
            if (!given) done({ rate: 24_000, stream });
            given = true;
            for (const piece of pieces) controller.enqueue(piece);
          },
          end: () => controller.close(),
          fail: (e) => (given ? controller.error(e) : failed(e)),
        });
      }),
  );
  const speakers = fakePlayer();
  const mouth = new ServerMouth({ player: () => speakers.player, speak });
  const events: string[] = [];
  mouth.start({
    level: () => {},
    speaking: (on) => void events.push(on ? "on" : "off"),
    failed: (problem, detail) => void events.push(`failed:${problem}:${detail}`),
  });
  return { ...speakers, mouth, asked, speak, events };
}
const settled = () => new Promise((done) => setTimeout(done, 0));

describe("ServerMouth", () => {
  it("says the sentences in order, preparing the next one", async () => {
    const { mouth, asked, played, events, drain } = setup();
    mouth.say("Un.");
    mouth.say("Deux.");
    mouth.say("Trois.");
    await settled();
    // The engine makes one sound at a time.
    expect(asked.map((a) => a.text)).toEqual(["Un."]);
    expect(events).toEqual([]);
    asked[0].give(pcm(0.1));
    await settled();
    // Played before the sentence is whole.
    expect(played.map((v) => Math.round(v * 10))).toEqual([1]);
    expect(events).toEqual(["on"]);
    asked[0].give(pcm(0.2));
    asked[0].end();
    await settled();
    // The next one is asked while the first is still heard.
    expect(asked.map((a) => a.text)).toEqual(["Un.", "Deux."]);
    asked[1].give(pcm(0.3));
    asked[1].end();
    await settled();
    asked[2].give(pcm(0.4));
    // The speakers run dry, but more is coming: still speaking.
    drain();
    expect(events).toEqual(["on"]);
    asked[2].end();
    await settled();
    expect(played.map((v) => Math.round(v * 10))).toEqual([1, 2, 3, 4]);
    drain();
    expect(events).toEqual(["on", "off"]);
    // And again.
    mouth.say("Quatre.");
    await settled();
    asked[3].give(pcm(0.5));
    await settled();
    expect(events).toEqual(["on", "off", "on"]);
  });

  it("puts back together a sample cut in two", async () => {
    const { mouth, asked, player } = setup();
    mouth.say("Un.");
    await settled();
    const bytes = pcm(0.5, 6);
    asked[0].give(bytes.slice(0, 3), bytes.slice(3, 4), bytes.slice(4));
    asked[0].end();
    await settled();
    const all = player.play.mock.calls.flatMap(([samples]) => [...samples]);
    expect(all).toHaveLength(6);
    for (const v of all) expect(v).toBeCloseTo(0.5, 3);
    expect(player.play.mock.calls.every(([, rate]) => rate === 24_000)).toBe(true);
  });

  it("is silent at once when stopped", async () => {
    const { mouth, asked, player, events } = setup();
    mouth.say("Un.");
    mouth.say("Deux.");
    await settled();
    asked[0].give(pcm(0.1));
    await settled();
    mouth.stop();
    expect(player.clear).toHaveBeenCalled();
    expect(asked[0].signal.aborted).toBe(true);
    expect(events).toEqual(["on", "off"]);
    await settled();
    expect(asked).toHaveLength(1);
    // Stopping what is silent says nothing.
    mouth.stop();
    expect(events).toEqual(["on", "off"]);
    mouth.say("Trois.");
    await settled();
    expect(asked[1].text).toBe("Trois.");
    asked[1].give(pcm(0.3));
    await settled();
    expect(events).toEqual(["on", "off", "on"]);
  });

  it("holds the sound and goes on", async () => {
    const { mouth, asked, player } = setup();
    mouth.say("Un.");
    await settled();
    asked[0].give(pcm(0.1));
    mouth.pause();
    expect(player.pause).toHaveBeenCalledTimes(1);
    mouth.resume();
    expect(player.resume).toHaveBeenCalledTimes(1);
    // Stopped while held: the next sentence must be heard.
    mouth.pause();
    mouth.stop();
    expect(player.resume).toHaveBeenCalledTimes(2);
  });

  it("tells a failure once, and forgets the rest", async () => {
    const { mouth, asked, events } = setup();
    mouth.say("Un.");
    mouth.say("Deux.");
    await settled();
    asked[0].fail(new CallError("engine_broken", "boom"));
    await settled();
    expect(events).toEqual(["failed:engine_broken:boom"]);
    expect(asked).toHaveLength(1);
    // Cut in the middle: no longer speaking.
    mouth.say("Trois.");
    await settled();
    asked[1].give(pcm(0.1));
    await settled();
    asked[1].fail(new TypeError("network"));
    await settled();
    expect(events.slice(1)).toEqual(["on", "off", "failed:engine_broken:network"]);
  });

  it("says nothing more once closed", async () => {
    const { mouth, asked, player, events } = setup();
    mouth.say("Un.");
    await settled();
    asked[0].give(pcm(0.1));
    await settled();
    mouth.close();
    expect(player.close).toHaveBeenCalledTimes(1);
    expect(asked[0].signal.aborted).toBe(true);
    mouth.say("Deux.");
    await settled();
    expect(asked).toHaveLength(1);
    expect(events).toEqual(["on"]);
  });
});
