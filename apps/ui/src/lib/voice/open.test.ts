// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import type { VoiceInstall } from "../proto/VoiceInstall";
import type { VoiceStatus } from "../proto/VoiceStatus";
import { prefs } from "../stores/prefs.svelte";
import { speak, transcribe } from "./api";
import { keepAwake, openEars, openMouth } from "./open";
import type { EarsEvents, MouthEvents } from "./types";

afterEach(() => vi.unstubAllGlobals());

const status = (engine: "local" | "openai" | "browser", state: VoiceInstall["state"] = "absent", language?: string) =>
  ({
    input: { engine, language },
    output: { engine, language },
    packages: (["whisper", "pocket"] as const).map((id) => ({
      package: id, name: id, size: 1, install: { state } as VoiceInstall,
    })),
    voices: [],
  }) as VoiceStatus;
const problem = (f: () => unknown) => {
  try {
    f();
  } catch (e) {
    return (e as { problem?: string }).problem;
  }
};

describe("the engines chosen", () => {
  it("wants a local engine to be installed", () => {
    for (const open of [openEars, openMouth]) {
      expect(problem(() => open(status("local")))).toBe("no_engine");
      expect(problem(() => open(status("local", "installing")))).toBe("no_engine");
      expect(problem(() => open(status("local", "installed")))).toBeUndefined();
      expect(problem(() => open(status("openai")))).toBeUndefined();
      // This browser has none.
      expect(problem(() => open(status("browser")))).toBe("no_engine");
    }
  });
});

describe("the languages of the voice", () => {
  it("speaks with any one of them", () => {
    const of = status("local");
    of.packages.push({ package: "pocket_english", name: "", size: 1, install: { state: "installed" } });
    expect(problem(() => openMouth(of))).toBeUndefined();
    expect(problem(() => openEars(of))).toBe("no_engine");
  });
});

describe("the engine of the browser", () => {
  it("listens", async () => {
    const made: Recognition[] = [];
    class Recognition {
      lang = "";
      continuous = false;
      interimResults = false;
      onresult: ((e: unknown) => void) | null = null;
      onspeechstart: (() => void) | null = null;
      onend: (() => void) | null = null;
      onerror: ((e: unknown) => void) | null = null;
      start = vi.fn();
      stop = vi.fn();
      abort = vi.fn();
      constructor() {
        made.push(this);
      }
    }
    vi.stubGlobal("webkitSpeechRecognition", Recognition);
    const events: string[] = [];
    const on: EarsEvents = {
      level: () => {},
      speechStart: () => void events.push("start"),
      speechEnd: () => void events.push("end"),
      heard: (text) => void events.push(`heard:${text}`),
      failed: (p) => void events.push(`failed:${p}`),
    };
    prefs.locale = "fr";
    const ears = openEars(status("browser"));
    await ears.start(on);
    const heard = made.at(-1)!;
    expect(heard.lang).toBe("fr-FR");
    expect(heard.start).toHaveBeenCalledTimes(1);
    heard.onspeechstart?.();
    const result = Object.assign([{ transcript: " Bonjour Thomas " }], { isFinal: true });
    heard.onresult?.({ resultIndex: 0, results: [result] });
    expect(events).toEqual(["start", "end", "heard:Bonjour Thomas"]);
    // Browsers end it by themselves after a silence: it goes on.
    heard.onend?.();
    await vi.waitFor(() => expect(made.flatMap((r) => r.start.mock.calls)).toHaveLength(2));
    made.at(-1)!.onerror?.({ error: "not-allowed" });
    expect(events.at(-1)).toBe("failed:mic_denied");
    ears.stop();
    const starts = () => made.flatMap((r) => r.start.mock.calls).length;
    const before = starts();
    made.at(-1)!.onend?.();
    await new Promise((done) => setTimeout(done, 50));
    expect(starts()).toBe(before);
  });

  it("speaks", () => {
    const said: { text: string; lang: string; onstart?: () => void; onend?: () => void }[] = [];
    vi.stubGlobal("SpeechSynthesisUtterance", class {
      lang = "";
      constructor(readonly text: string) {}
    });
    const synthesis = {
      speak: vi.fn((u: (typeof said)[number]) => void said.push(u)),
      cancel: vi.fn(), pause: vi.fn(), resume: vi.fn(), getVoices: () => [],
    };
    vi.stubGlobal("speechSynthesis", synthesis);
    const events: boolean[] = [];
    const on: MouthEvents = { level: () => {}, speaking: (v) => void events.push(v), failed: () => {} };
    const mouth = openMouth(status("browser", "absent", "en"));
    mouth.start(on);
    mouth.say("One.");
    mouth.say("Two.");
    said[0].onstart?.();
    said[0].onend?.();
    expect(events).toEqual([true]);
    expect(said.map((u) => u.text)).toEqual(["One.", "Two."]);
    expect(said[1].lang).toMatch(/^en/);
    said[1].onstart?.();
    said[1].onend?.();
    expect(events).toEqual([true, false]);
    mouth.say("Three.");
    said[2].onstart?.();
    synthesis.cancel.mockClear();
    mouth.stop();
    expect(synthesis.cancel).toHaveBeenCalled();
    expect(events).toEqual([true, false, true, false]);
  });
});

describe("the routes", () => {
  const signal = new AbortController().signal;
  it("sends the sound and reads the text", async () => {
    const fetch = vi.fn(async (_url: string, _init: RequestInit) => Response.json({ text: "ok" }));
    vi.stubGlobal("fetch", fetch);
    const wav = new ArrayBuffer(48);
    expect(await transcribe(wav, "fr", signal)).toBe("ok");
    const [url, init] = fetch.mock.calls[0];
    expect(url).toBe("/api/voice/transcribe?language=fr");
    expect(init).toMatchObject({ method: "POST", body: wav, headers: { "Content-Type": "audio/wav" } });
    expect(init.signal).toBe(signal);
  });
  it("asks for a sentence", async () => {
    const fetch = vi.fn(
      async (_url: string, _init: RequestInit) =>
        new Response(new Uint8Array([1, 0]), { headers: { "X-Sample-Rate": "24000" } }),
    );
    vi.stubGlobal("fetch", fetch);
    const sound = await speak("Ça va ?", signal);
    expect(sound.rate).toBe(24_000);
    expect([...(await sound.stream.getReader().read()).value!]).toEqual([1, 0]);
    const [url, init] = fetch.mock.calls[0];
    expect(url).toBe("/api/voice/speak");
    expect(JSON.parse(String(init.body))).toEqual({ text: "Ça va ?" });
  });
  it("tells whose voice it is to be", async () => {
    const bodies: unknown[] = [];
    vi.stubGlobal("fetch", async (_: string, init: RequestInit) => {
      bodies.push(JSON.parse(init.body as string));
      return new Response(new Uint8Array(2), { headers: { "X-Sample-Rate": "24000" } });
    });
    const signal = new AbortController().signal;
    await speak("a", signal, { bot: "jo" });
    await speak("a", signal, { voice: "jean" });
    await speak("a", signal);
    expect(bodies).toEqual([{ text: "a", bot: "jo" }, { text: "a", voice: "jean" }, { text: "a" }]);
  });

  it("tells what is missing from what is broken", async () => {
    const answers = (s: number) => async () => Response.json({ error: "parce que" }, { status: s });
    for (const [code, expected] of [[409, "no_engine"], [502, "engine_broken"], [500, "engine_broken"]] as const) {
      vi.stubGlobal("fetch", answers(code));
      await expect(speak("a", signal)).rejects.toMatchObject({ problem: expected, detail: "parce que" });
      await expect(transcribe(new ArrayBuffer(44), "fr", signal)).rejects.toMatchObject({ problem: expected });
    }
    vi.stubGlobal("fetch", async () => {
      throw new TypeError("Failed to fetch");
    });
    await expect(speak("a", signal)).rejects.toMatchObject({ problem: "disconnected" });
  });
});

describe("the screen", () => {
  it("stays on during the call, and never fails", async () => {
    const release = vi.fn(async () => {});
    const request = vi.fn(async (_: string) => ({ release }));
    vi.stubGlobal("navigator", { wakeLock: { request } });
    const done = keepAwake();
    await vi.waitFor(() => expect(request).toHaveBeenCalledWith("screen"));
    // The system takes it back when the page is hidden.
    document.dispatchEvent(new Event("visibilitychange"));
    await vi.waitFor(() => expect(request).toHaveBeenCalledTimes(2));
    done();
    await vi.waitFor(() => expect(release).toHaveBeenCalled());
    document.dispatchEvent(new Event("visibilitychange"));
    await new Promise((r) => setTimeout(r, 10));
    expect(request).toHaveBeenCalledTimes(2);
    vi.stubGlobal("navigator", {});
    keepAwake()();
  });
});
