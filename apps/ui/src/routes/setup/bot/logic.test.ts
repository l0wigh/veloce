import { describe, expect, it } from "vitest";
import type { BotDetails } from "../../../lib/proto/BotDetails";
import type { BotSpec } from "../../../lib/proto/BotSpec";
import { EMPTY } from "../flow.svelte";
import {
  changeAi, chosenModel, createFirst, firstBot, freeName, isPending, overwrites, shownPersona,
  shownProfile, type Change, type Creation,
} from "./logic";
import { PERSONALITIES } from "./profiles";

const spec = firstBot({
  name: "velo", provider: "p", model: " m ", policy: "smart", appearance: undefined, persona: "Kind.",
});

describe("the name", () => {
  it("is the first one free", () => {
    expect(freeName("velo", [])).toBe("velo");
    expect(freeName("velo", ["velo", "velo-2"])).toBe("velo-3");
  });
});

describe("the personality", () => {
  it("is the general one until something is chosen", () => {
    expect(shownProfile({})).toBe("general");
    expect(shownPersona({}, "fr")).toBe(PERSONALITIES.fr.general.text);
  });
  it("keeps a text written by hand, and says a choice would lose it", () => {
    const draft = { profile: "", persona: "Mine" };
    expect(shownPersona(draft, "en")).toBe("Mine");
    expect(overwrites(draft)).toBe(true);
    expect(overwrites({ profile: "", persona: "  " })).toBe(false);
    expect(overwrites({ profile: "dev" })).toBe(false);
  });
});

describe("the model", () => {
  it("is the one of the draft when listed, the default otherwise", () => {
    expect(chosenModel("p", "b", ["a", "b"], false)).toBe("b");
    expect(chosenModel("p", "gone", ["a", "b"], false)).toBe("a");
    expect(chosenModel("p", undefined, ["a"], false)).toBe("a");
  });
  it("is what was typed", () => {
    expect(chosenModel("p", "x", ["a"], true)).toBe("x");
    expect(chosenModel("p", "", ["a"], true)).toBe("");
    expect(chosenModel("p", "x", [], false)).toBe("x");
    expect(chosenModel("p", undefined, [], false)).toBe("");
  });
});

describe("the new bot", () => {
  it("has every tool and a persona file of its name", () => {
    expect(spec).toMatchObject({ name: "velo", model: "m", persona: "velo", policy: "smart" });
    expect(spec.tools.length).toBeGreaterThan(5);
    expect(spec).not.toHaveProperty("appearance");
  });
  it("has no persona file without a text", () => {
    expect(firstBot({ ...spec, policy: "smart", appearance: undefined, persona: "" }).persona).toBeNull();
  });
});

function creation(over: Partial<Creation> = {}) {
  const log: string[] = [];
  const server: Creation = {
    get: async () => ({ spec }) as BotDetails,
    create: async () => void log.push("create"),
    update: async () => void log.push("update"),
    conversation: async () => (log.push("conversation"), { id: 7 }),
    created: () => void log.push("created"),
    alive: () => true,
    ...over,
  };
  return { server, log };
}

describe("creating in two steps", () => {
  it("creates the bot then its conversation", async () => {
    const { server, log } = creation();
    expect(await createFirst(server, spec, "Kind.", false)).toBe(7);
    expect(log).toEqual(["create", "created", "conversation"]);
  });
  it("remembers the bot when the conversation fails, and does not create it again", async () => {
    const failing = creation({ conversation: () => Promise.reject(new Error("no")) });
    await expect(createFirst(failing.server, spec, "Kind.", false)).rejects.toThrow("no");
    expect(failing.log).toEqual(["create", "created"]);
    const saved = { ...EMPTY, bot: "velo" };
    expect(isPending(saved, ["velo"])).toBe(true);
    const again = creation();
    await createFirst(again.server, spec, "Kind.", true);
    expect(again.log).toEqual(["update", "conversation"]);
  });
  it("remembers nothing when the bot is refused", async () => {
    const { server, log } = creation({ create: () => Promise.reject(new Error("taken")) });
    await expect(createFirst(server, spec, "", false)).rejects.toThrow("taken");
    expect(log).toEqual([]);
  });
  it("stops when the screen was left", async () => {
    const { server, log } = creation({ alive: () => false });
    expect(await createFirst(server, spec, "", false)).toBeNull();
    expect(log).toEqual(["create", "created"]);
  });
  it("is not pending for a bot with its conversation, or one that is gone", () => {
    expect(isPending({ ...EMPTY, bot: "velo", conversation: 1 }, ["velo"])).toBe(false);
    expect(isPending({ ...EMPTY, bot: "velo" }, [])).toBe(false);
  });
});

function change(own: boolean) {
  const sent: BotSpec[] = [];
  const reset: number[] = [];
  const server: Change = {
    get: async () => ({ spec: { ...spec, light_model: "l", judge_model: "j" } }) as BotDetails,
    update: async (next) => void sent.push(next),
    hasOwnModel: async () => own,
    useBotModel: async (id) => void reset.push(id),
  };
  return { server, sent, reset };
}

describe("changing the AI of a bot", () => {
  it("drops the other models of the old provider", async () => {
    const { server, sent, reset } = change(false);
    await changeAi(server, "velo", 3, "q", "n");
    expect(sent[0]).toMatchObject({ provider: "q", model: "n", light_model: null, judge_model: null });
    expect(reset).toEqual([]);
  });
  it("keeps them with the same provider, and clears the model of the conversation", async () => {
    const { server, sent, reset } = change(true);
    await changeAi(server, "velo", 3, "p", "n");
    expect(sent[0]).toMatchObject({ light_model: "l", judge_model: "j" });
    expect(reset).toEqual([3]);
  });
});
