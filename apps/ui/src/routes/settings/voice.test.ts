// @vitest-environment jsdom
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { VoiceInstall } from "../../lib/proto/VoiceInstall";
import type { VoiceStatus } from "../../lib/proto/VoiceStatus";
import { prefs } from "../../lib/stores/prefs.svelte";
import type { VoiceControl } from "../../lib/voice/types";
import { categories } from "./categories";
import VoicePanel from "./VoicePanel.svelte";

let shown: ReturnType<typeof mount> | undefined;
beforeEach(() => void (prefs.locale = "fr"));
afterEach(() => {
  if (shown) void unmount(shown);
  document.body.innerHTML = "";
});

const status = (whisper: VoiceInstall, pocket: VoiceInstall, over: Partial<VoiceStatus> = {}): VoiceStatus => ({
  input: { engine: "local" },
  output: { engine: "local", voice: "jean" },
  packages: [
    { package: "whisper", name: "Whisper base", size: 92_182_293, install: whisper },
    { package: "pocket", name: "Pocket TTS", size: 279_787_126, install: pocket },
  ],
  voices: ["estelle", "jean", "cosette"],
  ...over,
});
function panel(value: VoiceStatus | null, failed = "") {
  const voice = {
    status: value, failed,
    load: vi.fn(async () => {}), set: vi.fn(async () => {}), install: vi.fn(async () => {}),
    remove: vi.fn(async () => {}), sample: vi.fn(async () => {}),
  } satisfies VoiceControl;
  shown = mount(VoicePanel, { target: document.body, props: { voice } });
  flushSync();
  return voice;
}
const card = (id: string) => document.querySelector<HTMLElement>(`[data-package="${id}"]`)!;
const button = (root: ParentNode, name: string) =>
  [...root.querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent?.trim()) === name);
const settle = async () => {
  await new Promise((done) => setTimeout(done, 0));
  flushSync();
};
function change(name: string, value: string) {
  const field = document.querySelector<HTMLInputElement | HTMLSelectElement>(`[name="${name}"]`)!;
  field.value = value;
  field.dispatchEvent(new Event("input", { bubbles: true }));
  field.dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
}

describe("VoicePanel", () => {
  const withEnglish = (french: VoiceInstall, english: VoiceInstall) => {
    const of = status({ state: "installed" }, french);
    of.packages.push({ package: "pocket_english", name: "Pocket TTS English", size: 280_000_000, install: english });
    return of;
  };
  const order = () => [...document.querySelectorAll<HTMLElement>("[data-package]")].map((e) => e.dataset.package);

  it("puts the languages on the same footing, that of the interface first", async () => {
    const voice = panel(withEnglish({ state: "absent" }, { state: "installed" }));
    expect(order()).toEqual(["pocket", "pocket_english", "whisper"]);
    expect(card("pocket_english").textContent).toMatch(/Installé · 280\sMo/);
    button(card("pocket"), "Installer : Français")!.click();
    await settle();
    expect(voice.install.mock.calls).toEqual([["pocket"]]);
    expect(button(card("pocket"), "Écouter : Français")).toBeUndefined();
    button(card("pocket_english"), "Écouter : English")!.click();
    await settle();
    expect((voice.sample.mock.calls as unknown as string[][])[0][0]).toContain("Hello");
    // English alone is enough to choose a voice.
    expect(document.querySelector('[name="output-voice"]')).not.toBeNull();
    prefs.locale = "en";
    flushSync();
    expect(order()).toEqual(["pocket_english", "pocket", "whisper"]);
  });

  it("gives up a download", async () => {
    const voice = panel(withEnglish({ state: "installed" }, { state: "installing", received: 1 }));
    button(card("pocket_english"), "Annuler : English")!.click();
    await settle();
    expect(voice.remove.mock.calls).toEqual([["pocket_english"]]);
  });

  it("asks for a language before a voice", () => {
    panel(withEnglish({ state: "absent" }, { state: "absent" }));
    expect(document.querySelector('[name="output-voice"]')).toBeNull();
    expect(document.body.textContent).toContain("Installe une langue");
  });

  it("folds the engines, unless another one is in use", () => {
    panel(withEnglish({ state: "installed" }, { state: "absent" }));
    expect(document.querySelector("details")!.open).toBe(false);
    void unmount(shown!);
    document.body.innerHTML = "";
    panel({ ...withEnglish({ state: "installed" }, { state: "absent" }), output: { engine: "browser" } });
    expect(document.querySelector("details")!.open).toBe(true);
    expect(button(document, "Écouter : Français")).toBeUndefined();
  });

  it("lets the human choose who listens", async () => {
    const both = (over: Partial<VoiceStatus>) => {
      const of = status({ state: "installed" }, { state: "installed" }, over);
      of.packages.unshift({ package: "tinyasr", name: "TinyASR", size: 66_424_652, install: { state: "installed" } });
      return of;
    };
    const voice = panel(both({ input: { engine: "local", language: "fr" }, listens: "tinyasr" }));
    expect(order()).toEqual(["pocket", "tinyasr", "whisper"]);
    expect(card("tinyasr").textContent).toContain("Utilisé");
    expect(card("tinyasr").textContent).toContain("français, anglais, allemand");
    expect(button(card("tinyasr"), "Utiliser : TinyASR")).toBeUndefined();
    button(card("whisper"), "Utiliser : Whisper base")!.click();
    await settle();
    expect(voice.set.mock.calls).toEqual([[{ input: { engine: "local", language: "fr", package: "whisper" } }]]);
    // Neither, when another server listens.
    void unmount(shown!);
    document.body.innerHTML = "";
    panel(both({ input: { engine: "browser" }, listens: "tinyasr" }));
    expect(card("tinyasr").textContent).toContain("Installé");
    expect(button(card("whisper"), "Utiliser : Whisper base")).toBeUndefined();
  });

  it("installs nothing by itself, and says what each engine weighs", async () => {
    const voice = panel(status({ state: "absent" }, { state: "absent" }));
    expect(voice.load).toHaveBeenCalledTimes(1);
    expect(voice.install).not.toHaveBeenCalled();
    expect(card("whisper").textContent).toContain("Whisper base");
    expect(card("whisper").textContent).toMatch(/92\sMo/);
    expect(card("pocket").textContent).toMatch(/280\sMo/);
    // Each on its own.
    button(card("pocket"), "Installer : Français")!.click();
    await settle();
    expect(voice.install.mock.calls).toEqual([["pocket"]]);
  });

  it("follows a download, tells a failure, and says what cannot run here", () => {
    panel(status({ state: "installing", received: 46_091_146 }, { state: "failed", message: "pas de réseau" }));
    const bar = card("whisper").querySelector("progress")!;
    expect(bar.value / bar.max).toBeCloseTo(0.5, 2);
    expect(card("whisper").textContent).toMatch(/50\s%/);
    expect(button(card("whisper"), "Installer : Whisper base")).toBeUndefined();
    expect(card("pocket").querySelector('[role="alert"]')!.textContent).toContain("pas de réseau");
    expect(button(card("pocket"), "Réessayer : Français")).toBeDefined();
    void unmount(shown!);
    document.body.innerHTML = "";
    panel(status({ state: "unsupported" }, { state: "unsupported" }));
    expect(card("whisper").textContent).toContain("Indisponible");
    expect(button(card("whisper"), "Installer : Whisper base")).toBeUndefined();
  });

  it("removes an engine", async () => {
    const voice = panel(status({ state: "installed" }, { state: "absent" }));
    button(card("whisper"), "Désinstaller : Whisper base")!.click();
    await settle();
    expect(voice.remove.mock.calls).toEqual([["whisper"]]);
  });

  it("changes one side without the other", async () => {
    const voice = panel(status({ state: "installed" }, { state: "installed" }));
    const engines = [...document.querySelectorAll<HTMLOptionElement>('[name="input-engine"] option')].map((o) => o.value);
    expect(engines).toEqual(["local", "openai", "browser"]);
    change("input-engine", "browser");
    await settle();
    expect(voice.set.mock.calls).toEqual([[{ input: { engine: "browser" } }]]);
    voice.set.mockClear();
    const voices = document.querySelector<HTMLSelectElement>('[name="output-voice"]')!;
    expect(voices.value).toBe("jean");
    expect([...voices.options].map((o) => o.value)).toEqual(["estelle", "jean", "cosette"]);
    change("output-voice", "cosette");
    await settle();
    expect(voice.set.mock.calls).toEqual([[{ output: { engine: "local", voice: "cosette" } }]]);
  });

  it("asks for the address of another server before using it", async () => {
    const voice = panel(status({ state: "absent" }, { state: "absent" }));
    expect(document.querySelector('[name="input-url"]')).toBeNull();
    change("input-engine", "openai");
    await settle();
    // Not saved while the address is missing: it could not work.
    expect(voice.set).not.toHaveBeenCalled();
    change("input-url", " https://api.groq.com/openai/v1 ");
    change("input-api-key-env", "GROQ_API_KEY");
    change("input-model", "whisper-large-v3-turbo");
    button(document, "Enregistrer")!.click();
    await settle();
    expect(voice.set.mock.calls).toEqual([
      [{
        input: {
          engine: "openai", url: "https://api.groq.com/openai/v1", api_key_env: "GROQ_API_KEY",
          model: "whisper-large-v3-turbo",
        },
      }],
    ]);
    // The human must know that their voice leaves.
    expect(document.body.textContent).toMatch(/ta voix (est|sera) envoyée/i);
  });

  it("tries the voice, and credits its makers", async () => {
    const voice = panel(status({ state: "absent" }, { state: "installed" }));
    button(document, "Écouter un essai")!.click();
    await settle();
    expect(voice.sample).toHaveBeenCalledTimes(1);
    expect((voice.sample.mock.calls as unknown as string[][])[0][0].length).toBeGreaterThan(10);
    expect(document.body.textContent).toContain("Kyutai");
    expect(document.body.textContent).toContain("CC BY 4.0");
  });

  it("says when it cannot be read", () => {
    const voice = panel(null, "déconnecté");
    expect(document.querySelector('[role="alert"]')!.textContent).toContain("déconnecté");
    button(document, "Réessayer")!.click();
    expect(voice.load).toHaveBeenCalledTimes(2);
  });

  it("has its page in the settings", () => {
    expect(categories.some((c) => c.href === "/settings/voice")).toBe(true);
  });
});
