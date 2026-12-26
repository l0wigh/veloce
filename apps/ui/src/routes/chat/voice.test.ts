// @vitest-environment jsdom
import { flushSync, mount, unmount, type Component } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { prefs } from "../../lib/stores/prefs.svelte";
import type { CallProblem, CallState, CallView } from "../../lib/voice/types";
import VoiceApproval from "./VoiceApproval.svelte";
import VoiceDock from "./VoiceDock.svelte";
import VoiceMeters from "./VoiceMeters.svelte";
import VoicePrompt from "./VoicePrompt.svelte";

let shown: ReturnType<typeof mount>[] = [];
beforeEach(() => void (prefs.locale = "fr"));
afterEach(() => {
  shown.forEach((c) => void unmount(c));
  shown = [];
  document.body.innerHTML = "";
});

function draw<P extends Record<string, unknown>>(component: Component<P>, props: P): HTMLElement {
  const target = document.body.appendChild(document.createElement("div"));
  shown.push(mount(component, { target, props }));
  flushSync();
  return target;
}

function fake(over: Partial<CallView> = {}) {
  return {
    conversation: 1, state: "listening", problem: null, detail: "", seconds: 84,
    userLevel: 0, botLevel: 0, muted: false, ptt: false, pttState: "idle", canInterrupt: false,
    toggleMute: vi.fn(), interrupt: vi.fn(), togglePtt: vi.fn(), press: vi.fn(), release: vi.fn(),
    retry: vi.fn(), end: vi.fn(),
    ...over,
  } satisfies CallView;
}
const prompt = (call: CallView, over = {}) =>
  draw(VoicePrompt, {
    call, bot: "koda", plan: false, keyboard: false, onkeyboard: () => {}, input: "Whisper base", output: "Pocket TTS",
    ...over,
  });
const button = (root: HTMLElement, name: string) => {
  const found = [...root.querySelectorAll("button")].find(
    (b) => (b.getAttribute("aria-label") ?? b.textContent?.trim()) === name,
  );
  if (!found) throw new Error(`no button "${name}" among ${[...root.querySelectorAll("button")].map((b) => b.getAttribute("aria-label") ?? b.textContent?.trim())}`);
  return found;
};

describe("VoicePrompt", () => {
  const titles: Record<CallState, string> = {
    connecting: "Connexion…",
    listening: "Écoute active",
    user_speaking: "Tu parles",
    transcribing: "Transcription…",
    thinking: "Réflexion…",
    tool: "Outil en cours",
    bot_speaking: "koda parle",
    muted: "Micro coupé",
    error: "Erreur audio",
  };
  it.each(Object.entries(titles))("draws %s", (state, title) => {
    const root = prompt(fake({ state: state as CallState, muted: state === "muted" }));
    const region = root.querySelector<HTMLElement>("[data-voice]")!;
    expect(region.getAttribute("role")).toBe("region");
    expect(region.dataset.voice).toBe(state);
    expect(region.querySelector("[data-voice-title]")!.textContent!.trim()).toBe(title);
    // Said to those who do not see it, without repeating the time each second.
    const status = region.querySelector('[role="status"]')!;
    expect(status.textContent).toContain(title);
    expect(status.textContent).not.toContain("01:24");
    expect(region.textContent).toContain("01:24");
    // One visual per state.
    expect(region.querySelector("[data-emblem]")!.getAttribute("data-emblem")).toBe(state);
  });

  it("names the engines really in use", () => {
    expect(prompt(fake({ state: "transcribing" })).textContent).toContain("Whisper base");
    expect(prompt(fake({ state: "bot_speaking" })).textContent).toContain("Pocket TTS");
  });

  it("shows the time of a long call", () => {
    expect(prompt(fake({ seconds: 3725 })).textContent).toContain("1:02:05");
    expect(prompt(fake({ seconds: 5 })).textContent).toContain("00:05");
  });

  it("gives its commands", () => {
    const call = fake({ state: "bot_speaking", canInterrupt: true });
    const onkeyboard = vi.fn();
    const root = prompt(call, { onkeyboard });
    button(root, "Couper le micro").click();
    expect(call.toggleMute).toHaveBeenCalledTimes(1);
    button(root, "Interrompre").click();
    expect(call.interrupt).toHaveBeenCalledTimes(1);
    const hold = button(root, "Maintenir pour parler");
    expect(hold.getAttribute("aria-pressed")).toBe("false");
    hold.click();
    expect(call.togglePtt).toHaveBeenCalledTimes(1);
    const keyboard = button(root, "Clavier");
    expect(keyboard.getAttribute("aria-expanded")).toBe("false");
    keyboard.click();
    expect(onkeyboard).toHaveBeenCalledTimes(1);
    button(root, "Quitter l'appel").click();
    expect(call.end).toHaveBeenCalledTimes(1);
    // None may send the form of the prompt.
    for (const b of root.querySelectorAll("button")) expect(b.type).toBe("button");
  });

  it("says when a command has no effect", () => {
    const root = prompt(fake({ state: "muted", muted: true }));
    expect(button(root, "Interrompre").disabled).toBe(true);
    expect(button(root, "Réactiver le micro").getAttribute("aria-pressed")).toBe("true");
  });

  it("holds to talk, with a finger, a mouse or the keyboard", () => {
    expect(prompt(fake()).querySelector("[data-ptt]")).toBeNull();
    const call = fake({ ptt: true });
    const bar = prompt(call).querySelector<HTMLButtonElement>("[data-ptt]")!;
    expect(bar.textContent).toContain("Maintenir pour parler");
    const pointer = (type: string) => {
      const e = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0 });
      bar.dispatchEvent(Object.assign(e, { pointerId: 1 }));
    };
    pointer("pointerdown");
    expect(call.press).toHaveBeenCalledTimes(1);
    pointer("pointerup");
    expect(call.release).toHaveBeenCalledTimes(1);
    pointer("pointerdown");
    pointer("pointercancel");
    expect(call.release).toHaveBeenCalledTimes(2);
    const key = (type: string, repeat = false) =>
      bar.dispatchEvent(new KeyboardEvent(type, { key: " ", bubbles: true, cancelable: true, repeat }));
    key("keydown");
    key("keydown", true);
    expect(call.press).toHaveBeenCalledTimes(3);
    key("keyup");
    expect(call.release).toHaveBeenCalledTimes(3);
    // The menu of a long press would take the finger away.
    const menu = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
    bar.dispatchEvent(menu);
    expect(menu.defaultPrevented).toBe(true);
    expect(prompt(fake({ ptt: true, pttState: "held" })).querySelector("[data-ptt]")!.textContent).toContain(
      "relâcher pour envoyer",
    );
    expect(prompt(fake({ ptt: true, pttState: "sending" })).querySelector("[data-ptt]")!.textContent).toContain(
      "Envoi",
    );
  });
});

describe("VoiceMeters", () => {
  const bars = (root: HTMLElement, who: string) =>
    [...root.querySelectorAll<HTMLElement>(`[data-meter="${who}"] [data-bar]`)].map((b) =>
      Number(/scaleY\(([\d.]+)\)/.exec(b.style.transform)![1]),
    );
  it("follows the real sound, each voice on its own", () => {
    const root = draw(VoiceMeters, { user: 0, bot: 0.8, name: "koda" });
    const [mine, its] = [bars(root, "user"), bars(root, "bot")];
    expect([mine.length, its.length]).toEqual([12, 12]);
    expect(Math.max(...mine)).toBeLessThan(0.3);
    expect(Math.max(...its)).toBeGreaterThan(0.6);
    for (const v of [...mine, ...its]) expect(v).toBeLessThanOrEqual(1);
    expect(root.textContent).toContain("Toi");
    expect(root.textContent).toContain("koda");
  });
});

describe("VoiceDock", () => {
  const cases: [CallProblem, string, string, "onretry" | "onsettings"][] = [
    ["mic_denied", "Accès au micro refusé", "Réessayer", "onretry"],
    ["no_engine", "Moteur vocal absent", "Installer", "onsettings"],
    ["engine_broken", "Moteur vocal en panne", "Changer de moteur", "onsettings"],
    ["disconnected", "Connexion perdue", "Reconnecter", "onretry"],
  ];
  it.each(cases)("explains %s and says what to do", (problem, title, action, called) => {
    const on = { onretry: vi.fn(), onsettings: vi.fn() };
    const root = draw(VoiceDock, { problem, detail: "out of memory", ...on });
    expect(root.querySelector('[role="alert"]')!.textContent).toContain(title);
    if (problem === "engine_broken") {
      expect(root.textContent).toContain("out of memory");
      button(root, "Réessayer").click();
      expect(on.onretry).toHaveBeenCalledTimes(1);
      on.onretry.mockClear();
    }
    button(root, action).click();
    for (const name of ["onretry", "onsettings"] as const) {
      expect(on[name]).toHaveBeenCalledTimes(name === called ? 1 : 0);
    }
  });
  it("draws nothing without a problem", () => {
    const root = draw(VoiceDock, { problem: null, detail: "", onretry: () => {}, onsettings: () => {} });
    expect(root.querySelector('[role="alert"]')).toBeNull();
    expect(root.textContent!.trim()).toBe("");
  });
});

describe("VoiceApproval", () => {
  it("shows the whole command, and only answers on a click", () => {
    const onanswer = vi.fn();
    const onlook = vi.fn();
    const request = {
      conversation: 1, callId: "c", bot: "koda", name: "shell", summary: "shell cargo test",
      reason: "", args: { command: "cargo test --release <b>x</b>" }, waiting: true,
    } as never;
    const root = draw(VoiceApproval, { request, more: 2, onanswer, onlook });
    const dialog = root.querySelector('[role="group"]')!;
    expect(dialog.textContent).toContain("koda");
    // As text, never as HTML.
    expect(root.querySelector("pre")!.textContent).toContain("cargo test --release <b>x</b>");
    expect(root.textContent).toContain("+2");
    // It never takes the focus: a key pressed for something else must not accept.
    expect(root.contains(document.activeElement)).toBe(false);
    button(root, "Refuser").click();
    button(root, "Accepter").click();
    expect(onanswer.mock.calls).toEqual([[false], [true]]);
    button(root, "Examiner").click();
    expect(onlook).toHaveBeenCalledTimes(1);
  });
});
