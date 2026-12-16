import { describe, expect, it } from "vitest";
import { fakeClient, settle } from "../stores/fake";
import { availableModels, fromValue, toValue, withChosen } from "./models";

describe("model choice", () => {
  it("round trips, models with spaces or slashes included", () => {
    const choice = { provider: "openrouter", model: "a/b c" };
    expect(fromValue(toValue(choice))).toEqual(choice);
    expect(fromValue(toValue(undefined))).toBeUndefined();
  });

  it("keeps the chosen model listed", () => {
    const listed = [{ provider: "p", models: ["x"] }];
    expect(withChosen(listed, { provider: "p", model: "x" })).toEqual(listed);
    expect(withChosen(listed, { provider: "p", model: "y" })[0].models).toEqual(["y", "x"]);
    expect(withChosen(listed, { provider: "q", model: "z" })[1]).toEqual({
      provider: "q",
      models: ["z"],
    });
  });

  it("only asks the providers that have what they need", async () => {
    const { client, socket } = fakeClient();
    client.start();
    socket().accept();
    const result = availableModels(client);
    socket().reply("provider.list", [
      { name: "ready", key_env: "K", has_key: true },
      { name: "nokey", key_env: "K", has_key: false },
      { name: "local", key_env: null, has_key: false },
    ]);
    await settle();
    const asked = socket()
      .sent.filter((r) => r.method === "provider.models")
      .map((r) => r.params.provider);
    expect(asked).toEqual(["ready", "local"]);
    socket().reply("provider.models", ["m"]);
    socket().fail("provider.models", "unreachable");
    expect(await result).toEqual([{ provider: "ready", models: ["m"] }]);
  });
});
