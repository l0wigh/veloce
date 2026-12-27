// A call: the microphone hears a file, the engines are played by the test.
import { existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { fakeVoice, writeMicrophone } from "./fake-voice";
import { newConversation, write } from "./helpers";
import { bot, DESKTOP, expect, MOCK, PHONE, test } from "./veloce";

const microphone = join(tmpdir(), `veloce-e2e-mic-${process.pid}.wav`);
writeMicrophone(microphone);
test.use({
  launchOptions: {
    args: [
      "--use-fake-ui-for-media-stream",
      "--use-fake-device-for-media-stream",
      `--use-file-for-fake-audio-capture=${microphone}`,
      "--autoplay-policy=user-gesture-required",
    ],
  },
});

const call = (page: Page) => page.getByRole("region", { name: "Voice call" });
const talk = (page: Page) => page.getByRole("button", { name: "Talk", exact: true }).click();

test("a conversation out loud, then back to the keyboard", async ({ veloce, browsers }) => {
  const voice = await fakeVoice();
  voice.heard.push("Bonjour Atlas.");
  await veloce.install({ atlas: bot("atlas") }, MOCK + voice.config);
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  const text = page.getByRole("textbox", { name: "Message atlas" });
  await text.fill("a draft");
  await talk(page);
  await expect(call(page)).toBeVisible();
  await expect(text).toBeHidden();
  // Heard, sent, answered, said.
  await expect(page.getByText("(mock) Bonjour Atlas.")).toBeVisible({ timeout: 20_000 });
  await expect(page.getByText("Voice", { exact: true })).toBeVisible();
  await expect.poll(() => voice.spoken.join(" ")).toContain("Bonjour Atlas.");
  await expect(call(page)).toHaveAttribute("data-voice", "bot_speaking");
  await expect(call(page)).toHaveAttribute("data-voice", "listening");
  expect(voice.sounds[0].includes("WAVE")).toBe(true);
  // The keyboard is there meanwhile, with what was typed.
  await page.getByRole("button", { name: "Keyboard" }).click();
  await expect(text).toHaveValue("a draft");
  await page.getByRole("button", { name: "Mute the microphone" }).click();
  await expect(call(page)).toHaveAttribute("data-voice", "muted");
  await page.getByRole("button", { name: "Leave the call" }).click();
  await expect(call(page)).toBeHidden();
  await expect(text).toHaveValue("a draft");
  voice.close();
});

test("what was said is still there once the page is loaded again", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(DESKTOP);
  const { id } = await veloce.rpc<{ id: number }>("conversation.create", { bot: "atlas" });
  await veloce.rpc("message.send", { conversation: id, text: "Said out loud", spoken: true });
  await page.goto(`/c/${id}`);
  await expect(page.getByText("(mock) Said out loud")).toBeVisible();
  await page.reload();
  await expect(page.getByText("(mock) Said out loud")).toBeVisible();
  await expect(page.getByText("Voice", { exact: true })).toBeVisible();
  // The instruction is for the model alone.
  await expect(page.getByText("transcribed automatically")).toBeHidden();
});

test("a connection lost during a call: nothing is said twice", async ({ veloce, browsers }) => {
  const voice = await fakeVoice();
  voice.heard.push("Bonjour", write("spoken.txt", "x"));
  await veloce.install({ careful: bot("careful", "strict") }, MOCK + voice.config);
  const page = await browsers.open(DESKTOP);
  await page.addInitScript(() => {
    const sockets: WebSocket[] = [];
    Object.assign(window, { sockets });
    window.WebSocket = class extends WebSocket {
      constructor(url: string | URL, protocols?: string | string[]) {
        super(url, protocols);
        sockets.push(this);
      }
    };
  });
  await page.goto(await veloce.openLink());
  await expect(page.locator("nav")).toBeAttached();
  await newConversation(page, "careful");
  await talk(page);
  // A first reply is over, and the second turn waits for the human: the history
  // then comes back with the first one alone, before the events of the second.
  await expect.poll(() => voice.spoken.join(" "), { timeout: 20_000 }).toContain("Bonjour");
  await expect(page.getByRole("group", { name: "Permission request" })).toBeVisible({ timeout: 20_000 });
  await page.getByRole("button", { name: "Mute the microphone" }).click();
  await page.waitForTimeout(3000);
  const before = [...voice.spoken];
  const count = () => page.evaluate(() => (window as unknown as { sockets: WebSocket[] }).sockets.length);
  const sockets = await count();
  await page.evaluate(() => (window as unknown as { sockets: WebSocket[] }).sockets.at(-1)!.close());
  await expect.poll(count).toBeGreaterThan(sockets);
  await page.waitForTimeout(4000);
  await expect(page.getByRole("group", { name: "Permission request" })).toBeVisible();
  expect(voice.spoken).toEqual(before);
  voice.close();
});

test("the microphone does not outlive the page of the conversation", async ({ veloce, browsers }) => {
  const voice = await fakeVoice();
  await veloce.install({ atlas: bot("atlas") }, MOCK + voice.config);
  const page = await browsers.open(DESKTOP);
  await page.addInitScript(() => {
    const tracks: MediaStreamTrack[] = [];
    Object.assign(window, { tracks });
    const open = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async (c) => {
      const stream = await open(c);
      tracks.push(...stream.getTracks());
      return stream;
    };
  });
  await page.goto(await veloce.openLink());
  await expect(page.locator("nav")).toBeAttached();
  await newConversation(page, "atlas");
  const live = () =>
    page.evaluate(() =>
      (window as unknown as { tracks: MediaStreamTrack[] }).tracks.map((t) => t.readyState),
    );
  await talk(page);
  await expect(call(page)).toHaveAttribute("data-voice", "listening");
  expect(await live()).toEqual(["live"]);
  // Within the application: a page loaded again would close it anyway.
  await page.evaluate(() => {
    history.pushState(null, "", "/settings");
    dispatchEvent(new PopStateEvent("popstate"));
  });
  await expect(call(page)).toBeHidden();
  await expect.poll(live).toEqual(["ended"]);
  voice.close();
});

test("one call at a time, whatever the device", async ({ veloce, browsers }) => {
  const voice = await fakeVoice();
  await veloce.install({ atlas: bot("atlas") }, MOCK + voice.config);
  const computer = await browsers.paired(DESKTOP);
  await newConversation(computer, "atlas");
  await talk(computer);
  await expect(call(computer)).toHaveAttribute("data-voice", "listening");
  const phone = await browsers.paired(PHONE);
  await phone.goto(new URL(computer.url()).pathname);
  await talk(phone);
  await expect(call(phone)).toBeVisible();
  await expect(call(computer)).toBeHidden();
  await expect(computer.getByRole("alert")).toContainText("Call taken elsewhere");
  await computer.getByRole("button", { name: "Take it back here" }).click();
  await expect(call(computer)).toBeVisible();
  await expect(call(phone)).toBeHidden();
  // Once left, nobody listens any more: the microphone speaks every seven seconds.
  await computer.getByRole("button", { name: "Leave the call" }).click();
  await expect(call(computer)).toBeHidden();
  await computer.waitForTimeout(1500);
  const sounds = voice.sounds.length;
  await computer.waitForTimeout(8000);
  expect(voice.sounds.length).toBe(sounds);
  voice.close();
});

test("hold to talk, on a phone, kept for the next call", async ({ veloce, browsers }) => {
  const voice = await fakeVoice();
  await veloce.install({ atlas: bot("atlas") }, MOCK + voice.config);
  const page = await browsers.paired(PHONE);
  await newConversation(page, "atlas");
  await talk(page);
  await expect(call(page)).toBeVisible();
  await page.getByRole("button", { name: "Hold to talk" }).click();
  await expect(call(page)).toContainText("Hold the button to talk");
  // The microphone speaks every seven seconds: nothing of it leaves.
  await page.waitForTimeout(1500);
  const before = voice.sounds.length;
  await page.waitForTimeout(8000);
  expect(voice.sounds.length).toBe(before);
  const button = page.locator("[data-ptt]");
  await button.hover();
  await page.mouse.down();
  await expect(call(page)).toHaveAttribute("data-voice", "user_speaking");
  await page.waitForTimeout(8000);
  await page.mouse.up();
  await expect.poll(() => voice.sounds.length).toBe(before + 1);
  await expect(call(page)).toHaveAttribute("data-voice", "listening");
  await page.getByRole("button", { name: "Leave the call" }).click();
  await expect(call(page)).toBeHidden();
  await talk(page);
  await expect(button).toBeVisible();
  voice.close();
});

test("the settings of the microphone, on a small phone", async ({ veloce, browsers }) => {
  const voice = await fakeVoice();
  await veloce.install({ atlas: bot("atlas") }, MOCK + voice.config);
  const page = await browsers.paired(PHONE);
  await page.setViewportSize({ width: 320, height: 640 });
  await page.goto("/settings/voice");
  const sliders = page.getByRole("slider");
  await expect(sliders).toHaveCount(2);
  for (const slider of await sliders.all()) {
    const old = await slider.inputValue();
    await slider.press("ArrowRight");
    await expect(slider).not.toHaveValue(old);
  }
  const values = await sliders.evaluateAll((all) => all.map((s) => (s as HTMLInputElement).value));
  await page.reload();
  await expect(sliders).toHaveCount(2);
  expect(await sliders.evaluateAll((all) => all.map((s) => (s as HTMLInputElement).value))).toEqual(values);
  const width = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  expect(width).toBeLessThanOrEqual(0);
  voice.close();
});

test("a permission during a call, on a phone", async ({ veloce, browsers }) => {
  const voice = await fakeVoice();
  voice.heard.push(write("spoken.txt", "x"));
  await veloce.install({ careful: bot("careful", "strict") }, MOCK + voice.config);
  const page = await browsers.paired(PHONE);
  await newConversation(page, "careful");
  await talk(page);
  const request = page.getByRole("group", { name: "Permission request" });
  await expect(request).toContainText("spoken.txt", { timeout: 20_000 });
  // Said out loud; one place to answer, not two.
  await expect.poll(() => voice.spoken.join(" ")).toContain("Look at the screen");
  await expect(page.getByRole("button", { name: "Look at the request" })).toBeHidden();
  const file = join(veloce.home, "veloce-work", "spoken.txt");
  expect(existsSync(file)).toBe(false);
  await request.getByRole("button", { name: "Allow" }).click();
  await expect.poll(() => existsSync(file)).toBe(true);
  await expect(request).toBeHidden();
  const width = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  expect(width).toBeLessThanOrEqual(0);
  voice.close();
});

test("nothing is installed by itself, and it is said", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await talk(page);
  await expect(page.getByText("No voice engine", { exact: true })).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Message atlas" })).toBeVisible();
  await page.getByRole("button", { name: "Install", exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/voice$/);
  await expect(page.getByText("Whisper base").first()).toBeVisible();
  expect(existsSync(join(veloce.data, "voice", "whisper"))).toBe(false);
});

test("an engine that fails, a microphone refused", async ({ veloce, browsers }) => {
  const voice = await fakeVoice();
  voice.fail(500);
  await veloce.install({ atlas: bot("atlas") }, MOCK + voice.config);
  // The refusal of the engine is written in the console by the browser itself.
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await talk(page);
  await expect(page.getByRole("alert")).toContainText("out of memory", { timeout: 20_000 });
  browsers.problems.splice(0, Infinity, ...browsers.problems.filter((p) => !p.includes("502")));
  await page.getByRole("button", { name: "Leave the call" }).click();
  await page.evaluate(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      throw new DOMException("Permission denied", "NotAllowedError");
    };
  });
  await talk(page);
  await expect(page.getByRole("alert")).toContainText("Microphone access denied");
  await page.getByRole("button", { name: "Leave the call" }).click();
  await expect(page.getByRole("textbox", { name: "Message atlas" })).toBeVisible();
  voice.close();
});
