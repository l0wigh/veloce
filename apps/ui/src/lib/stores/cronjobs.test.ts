import { describe, expect, it } from "vitest";
import type { CronJob } from "../proto/CronJob";
import { fakeClient, settle } from "./fake";
import { CronStore } from "./cronjobs.svelte";

function job(id: string, enabled = true): CronJob {
  const [bot, name] = id.split("/");
  return {
    id,
    bot,
    name,
    schedule: "*/5 * * * *",
    prompt: "p",
    conversation: null,
    dedicated: false,
    enabled,
    catch_up: false,
    on_overlap: "skip",
    last_run: null,
    next_run: null,
    last_ticket: null,
  };
}

describe("CronStore", () => {
  it("fetches the jobs when the server is ready", async () => {
    const { client, socket } = fakeClient();
    const cronjobs = new CronStore(client);
    client.start();
    socket().onopen?.({});
    socket().reply("server.hello", {
      version: "1",
      protocol: 1,
      capabilities: ["cron.list"],
      default_folder: "/w",
    });
    await settle();
    socket().reply("cron.list", [job("a/n"), job("a/m", false)]);
    await settle();
    expect(cronjobs.list.map((j) => j.id)).toEqual(["a/n", "a/m"]);
    client.stop();
  });

  it("keeps the list empty when the server has no cron methods", async () => {
    const { client, socket } = fakeClient();
    const cronjobs = new CronStore(client);
    client.start();
    socket().accept([]);
    await settle();
    expect(cronjobs.list).toEqual([]);
    client.stop();
  });

  it("refreshes the list after an action", async () => {
    const { client, socket } = fakeClient();
    const cronjobs = new CronStore(client);
    client.start();
    socket().accept(["cron.list", "cron.enable"]);
    await settle();
    socket().reply("cron.list", [job("a/n")]);
    await settle();
    expect(cronjobs.list.map((j) => j.id)).toEqual(["a/n"]);

    const done = cronjobs.enable("a/n", false);
    socket().reply("cron.enable", job("a/n", false));
    await settle();
    socket().reply("cron.list", [job("a/n", false)]);
    await done;
    expect(cronjobs.list[0]?.enabled).toBe(false);
    const sent = socket().sent.at(-1);
    expect(sent?.method).toBe("cron.list");
    client.stop();
  });

  it("adds a job and refreshes the list", async () => {
    const { client, socket } = fakeClient();
    const cronjobs = new CronStore(client);
    client.start();
    socket().accept(["cron.list", "cron.add"]);
    await settle();
    socket().reply("cron.list", []);
    await settle();

    const done = cronjobs.add({ bot: "a", name: "n", schedule: "*/5 * * * *", prompt: "p" });
    const sent = socket().sent.find((r) => r.method === "cron.add");
    expect(sent?.params).toEqual({ bot: "a", name: "n", schedule: "*/5 * * * *", prompt: "p" });
    socket().reply("cron.add", job("a/n"));
    await settle();
    socket().reply("cron.list", [job("a/n")]);
    await done;
    expect(cronjobs.list.map((j) => j.id)).toEqual(["a/n"]);
    client.stop();
  });
});
