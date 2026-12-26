// @vitest-environment jsdom
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../lib/voice/mic", () => ({ openMic: vi.fn() }));

import type { VoiceStatus } from "../../lib/proto/VoiceStatus";
import { prefs } from "../../lib/stores/prefs.svelte";
import { openMic } from "../../lib/voice/mic";
import type { VoiceControl } from "../../lib/voice/types";
import VoicePanel from "./VoicePanel.svelte";

let shown: ReturnType<typeof mount> | undefined;
let push: (samples: Float32Array) => void = () => {};
const stop = vi.fn();

beforeEach(() => {
  prefs.locale = "fr";
  prefs.voiceThreshold = 0.012;
  prefs.voiceSilence = 700;
  push = () => {};
  stop.mockClear();
  vi.mocked(openMic).mockReset();
  vi.mocked(openMic).mockImplementation(async (onframe) => {
    push = onframe;
    return { rate: 48_000, stop };
  });
});
afterEach(() => {
  if (shown) void unmount(shown);
  shown = undefined;
  document.body.innerHTML = "";
  Object.defineProperty(document, "visibilityState", { configurable: true, value: "visible" });
});

const status = (engine: "local" | "browser" = "local"): VoiceStatus =>
  ({
    input: { engine },
    output: { engine: "local" },
    packages: [
      { package: "whisper", name: "Whisper", size: 1, install: { state: "installed" } },
      { package: "pocket", name: "Pocket TTS", size: 1, install: { state: "installed" } },
    ],
    voices: ["jean"],
  }) as VoiceStatus;

function panel(value = status()) {
  const voice: VoiceControl = {
    status: value,
    failed: "",
    load: vi.fn(async () => {}),
    set: vi.fn(async () => {}),
    install: vi.fn(async () => {}),
    remove: vi.fn(async () => {}),
    sample: vi.fn(async () => {}),
  };
  shown = mount(VoicePanel, { target: document.body, props: { voice } });
  flushSync();
  return voice;
}
const settle = async () => {
  await new Promise((done) => setTimeout(done, 0));
  flushSync();
};
const button = (name: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === name);

function slide(name: string, value: number) {
  const input = document.querySelector<HTMLInputElement>(`[name="${name}"]`)!;
  input.value = String(value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

describe("the microphone settings of the panel", () => {
  it("shows the two sliders, remembers them on this device, and says when the browser listens", () => {
    panel();
    const threshold = document.querySelector<HTMLInputElement>('[name="voice-threshold"]')!;
    const silence = document.querySelector<HTMLInputElement>('[name="voice-silence"]')!;
    expect(threshold.type).toBe("range");
    expect(threshold.min).toBe("0.005");
    expect(threshold.max).toBe("0.1");
    expect(silence.type).toBe("range");
    expect(silence.min).toBe("500");
    expect(silence.max).toBe("3000");
    expect(silence.step).toBe("100");
    expect(document.body.textContent).toContain("Volume minimum du micro");
    expect(document.body.textContent).toContain("Silence avant l'envoi");
    expect(document.body.textContent).toMatch(/propres à cet appareil/);
    expect(document.body.textContent).toMatch(/prochain appel/);
    expect(openMic).not.toHaveBeenCalled();

    slide("voice-threshold", 0.05);
    slide("voice-silence", 1500);
    expect(prefs.voiceThreshold).toBe(0.05);
    expect(prefs.voiceSilence).toBe(1500);
    expect(localStorage.getItem("veloce.voice-threshold")).toBe("0.05");
    expect(localStorage.getItem("veloce.voice-silence")).toBe("1500");
    expect(document.body.textContent).toContain("1,5");

    void unmount(shown!);
    document.body.innerHTML = "";
    panel(status("browser"));
    expect(document.querySelector('[name="voice-threshold"]')).toBeNull();
    expect(document.querySelector('[name="voice-silence"]')).toBeNull();
    expect(document.body.textContent).toMatch(/navigateur/i);
    expect(document.body.textContent).toMatch(/ne s'appliquent pas/);
  });

  it("opens the microphone only on a click, shows its level and the threshold mark", async () => {
    panel();
    expect(openMic).not.toHaveBeenCalled();
    button("Tester le micro")!.click();
    await settle();
    expect(openMic).toHaveBeenCalledTimes(1);

    const meter = document.querySelector<HTMLElement>(".mic-meter")!;
    const fill = document.querySelector<HTMLElement>("[data-mic-level]")!;
    const mark = document.querySelector<HTMLElement>("[data-mic-threshold]")!;
    // Same scale as the slider: 0.005 to 0.1.
    const left = (value: number) => ((value - 0.005) / 0.095) * 100;
    expect(Number.parseFloat(mark.style.left)).toBeCloseTo(left(0.012), 3);
    push(Float32Array.from({ length: 100 }, () => 0.05));
    flushSync();
    expect(Number.parseFloat(fill.style.width)).toBeCloseTo(((0.05 - 0.005) / 0.095) * 100, 3);
    expect(meter.getAttribute("aria-valuenow")).toBe("0.05");

    slide("voice-threshold", 0.05);
    expect(Number.parseFloat(mark.style.left)).toBeCloseTo(left(0.05), 3);
    button("Arrêter le micro")!.click();
    await settle();
    expect(stop).toHaveBeenCalledTimes(1);
    expect(button("Tester le micro")).toBeDefined();
    expect(document.querySelector<HTMLElement>("[data-mic-level]")!.style.width).toBe("0%");
  });

  it("closes the test microphone when the page is hidden or leaves", async () => {
    panel();
    button("Tester le micro")!.click();
    await settle();
    expect(openMic).toHaveBeenCalledTimes(1);

    Object.defineProperty(document, "visibilityState", { configurable: true, value: "hidden" });
    document.dispatchEvent(new Event("visibilitychange"));
    flushSync();
    expect(stop).toHaveBeenCalledTimes(1);
    expect(button("Tester le micro")).toBeDefined();

    button("Tester le micro")!.click();
    await settle();
    expect(openMic).toHaveBeenCalledTimes(2);
    Object.defineProperty(document, "visibilityState", { configurable: true, value: "visible" });
    document.dispatchEvent(new Event("visibilitychange"));
    flushSync();
    expect(stop).toHaveBeenCalledTimes(1);

    void unmount(shown!);
    shown = undefined;
    expect(stop).toHaveBeenCalledTimes(2);
  });
});
