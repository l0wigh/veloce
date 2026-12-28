import { describe, expect, it } from "vitest";
import { EMPTY, type Saved } from "../flow.svelte";
import {
  cardWanted,
  doneCount,
  hasNoBot,
  items,
  nothingLeft,
  publicLink,
  unfinished,
  type Facts,
} from "./logic";

const bots = { loaded: true, names: ["velo"], broken: {} };
const none = { loaded: true, names: [], broken: {} };
const saved = (change: Partial<Saved>): Saved => ({ ...EMPTY, ...change });

const facts = (change: Partial<Facts> = {}): Facts => ({
  canPair: true,
  canPush: true,
  canVoice: true,
  otherDevice: false,
  publicAddress: true,
  pushAvailable: true,
  subscribed: false,
  installed: false,
  secure: true,
  support: "ok",
  voiceSeen: false,
  ...change,
});

const of = (f: Facts, id: string) => items(f).find((i) => i.id === id);

describe("what the home screen shows", () => {
  it("knows a new install from one with a damaged bot", () => {
    expect(hasNoBot(none)).toBe(true);
    expect(hasNoBot({ ...none, broken: { velo: "unreadable" } })).toBe(false);
    expect(hasNoBot({ ...none, loaded: false })).toBe(false);
    expect(hasNoBot(bots)).toBe(false);
  });

  it("reminds only of an assistant left unfinished", () => {
    expect(unfinished("started")).toBe(true);
    expect(unfinished("left")).toBe(true);
    expect(unfinished("done")).toBe(false);
    expect(unfinished("none")).toBe(false);
  });

  it("shows the card only after the assistant", () => {
    expect(cardWanted(saved({ status: "done" }), bots)).toBe(true);
    for (const status of ["none", "started", "left"] as const) {
      expect(cardWanted(saved({ status }), bots)).toBe(false);
    }
    expect(cardWanted(saved({ status: "done", cardHidden: true }), bots)).toBe(false);
    expect(cardWanted(saved({ status: "done" }), none)).toBe(false);
    expect(cardWanted(saved({ status: "done" }), { ...bots, loaded: false })).toBe(false);
  });
});

describe("the lines of the card", () => {
  it("starts with everything to do", () => {
    const list = items(facts());
    expect(list.map((i) => i.state)).toEqual(["todo", "todo", "todo", "todo"]);
    expect(doneCount(list)).toBe(0);
    expect(nothingLeft(list)).toBe(false);
  });

  it("is over once everything is done", () => {
    const list = items(
      facts({ otherDevice: true, installed: true, subscribed: true, voiceSeen: true }),
    );
    expect(doneCount(list)).toBe(4);
    expect(nothingLeft(list)).toBe(true);
  });

  it("is over when the rest cannot be done", () => {
    const local = facts({ publicAddress: false, installed: true, subscribed: true, voiceSeen: true });
    expect(of(local, "phone")).toMatchObject({ state: "unavailable", reason: "need_public" });
    expect(nothingLeft(items(local))).toBe(true);
    expect(doneCount(items(local))).toBe(3);
  });

  it("keeps the local machine able to install and be notified", () => {
    const local = facts({ publicAddress: false });
    expect(of(local, "install")?.state).toBe("todo");
    expect(of(local, "push")?.state).toBe("todo");
  });

  it("needs a secure address", () => {
    const plain = facts({ secure: false, support: "insecure", publicAddress: false });
    for (const id of ["install", "push"]) {
      expect(of(plain, id)).toMatchObject({ state: "unavailable", reason: "need_secure" });
    }
  });

  it("says that the browser refused the notifications", () => {
    expect(of(facts({ support: "denied" }), "push")).toMatchObject({ reason: "push_denied" });
  });

  it("leaves to do what could not be checked", () => {
    const failed = facts({
      otherDevice: undefined,
      publicAddress: undefined,
      pushAvailable: undefined,
      subscribed: undefined,
    });
    expect(items(failed).map((i) => i.state)).toEqual(["todo", "todo", "todo", "todo"]);
  });

  it("counts a phone already paired, whatever the address", () => {
    expect(of(facts({ otherDevice: true, publicAddress: false }), "phone")?.state).toBe("done");
  });

  it("has no line for what the server cannot do", () => {
    const list = items(facts({ canPair: false, canPush: false, canVoice: false }));
    expect(list.map((i) => i.id)).toEqual(["install"]);
  });

  it("knows a public address", () => {
    expect(publicLink("https://veloce.example.org/pair#c=x")).toBe(true);
    expect(publicLink("http://127.0.0.1:7878/pair#c=x")).toBe(false);
    expect(publicLink("https://localhost/")).toBe(false);
    expect(publicLink("http://veloce.example.org/")).toBe(false);
  });
});
