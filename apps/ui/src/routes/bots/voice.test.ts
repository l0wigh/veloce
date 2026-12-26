// @vitest-environment jsdom
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { VoiceStatus } from "../../lib/proto/VoiceStatus";
import { prefs } from "../../lib/stores/prefs.svelte";
import type { VoiceControl } from "../../lib/voice/types";
import VoiceChoice from "./VoiceChoice.svelte";

let shown: ReturnType<typeof mount> | undefined;
beforeEach(() => void (prefs.locale = "fr"));
afterEach(() => {
  if (shown) void unmount(shown);
  shown = undefined;
  document.body.innerHTML = "";
});

const status = (engine: "local" | "openai" = "local"): VoiceStatus => ({
  input: { engine: "local" },
  output: { engine },
  packages: [],
  voices: ["estelle", "jean"],
});

function show(value: string, of: VoiceStatus = status(), disabled = false) {
  const voice = {
    status: of, failed: "",
    load: vi.fn(async () => {}), set: vi.fn(async () => {}), install: vi.fn(async () => {}),
    remove: vi.fn(async () => {}), sample: vi.fn(async (_: string, __?: string) => {}),
  } satisfies VoiceControl;
  const props = { value, disabled, voice };
  shown = mount(VoiceChoice, { target: document.body, props });
  flushSync();
  const select = document.querySelector("select")!;
  const listen = () => document.querySelector("button");
  return { voice, select, listen };
}

describe("the voice of a bot", () => {
  it("offers the general voice and those of the server", () => {
    const { voice, select } = show("");
    expect(voice.load).toHaveBeenCalledTimes(1);
    expect([...select.options].map((o) => [o.value, o.textContent])).toEqual([
      ["", "Voix générale"],
      ["estelle", "estelle"],
      ["jean", "jean"],
    ]);
    expect(select.value).toBe("");
  });

  it("plays the voice chosen, saved or not", async () => {
    const { voice, select, listen } = show("");
    listen()!.click();
    expect(voice.sample.mock.calls[0][1]).toBeUndefined();
    // The button is busy until the sentence was heard.
    await new Promise((done) => setTimeout(done, 0));
    flushSync();
    select.value = "jean";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    listen()!.click();
    expect(voice.sample.mock.calls.at(-1)![1]).toBe("jean");
  });

  it("drops a name the server does not have", () => {
    expect(show("jaen").select.value).toBe("");
  });

  it("says that another engine has its own voices, and plays nothing", () => {
    const { listen } = show("jean", status("openai"));
    expect(listen()).toBeNull();
    expect(document.body.textContent).toContain("moteur de ce serveur");
  });

  it("can be listened to on a bot that cannot be changed", () => {
    const { select, listen } = show("jean", status(), true);
    expect(select.disabled).toBe(true);
    expect(listen()!.disabled).toBe(false);
  });
});
