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

  /** A store whose first `cron.list` gave `list`. */
  async function loaded(capabilities: string[], list: CronJob[]) {
    const { client, socket } = fakeClient();
    const cronjobs = new CronStore(client);
    client.start();
    socket().accept(["cron.list", ...capabilities]);
    await settle();
    expect(cronjobs.loaded).toBe(false);
    socket().reply("cron.list", list);
    await settle();
    expect(cronjobs.loaded).toBe(true);
    return { client, socket, cronjobs };
  }

  it("sends the id and the state to cron.enable", async () => {
    const { client, socket, cronjobs } = await loaded(["cron.enable"], [job("a/n")]);
    const done = cronjobs.enable("a/n", false);
    expect(socket().sent.find((r) => r.method === "cron.enable")?.params).toEqual({
      id: "a/n",
      enabled: false,
    });
    socket().reply("cron.enable", job("a/n", false));
    await settle();
    socket().reply("cron.list", [job("a/n", false)]);
    await done;
    client.stop();
  });

  it("removes a job and refreshes the list", async () => {
    const { client, socket, cronjobs } = await loaded(["cron.remove"], [job("a/n"), job("a/m")]);
    const done = cronjobs.remove("a/n");
    expect(socket().sent.find((r) => r.method === "cron.remove")?.params).toEqual({ id: "a/n" });
    socket().reply("cron.remove", null);
    await settle();
    socket().reply("cron.list", [job("a/m")]);
    await done;
    expect(cronjobs.list.map((j) => j.id)).toEqual(["a/m"]);
    client.stop();
  });

  it("runs a job, answers its ticket and refreshes the list", async () => {
    const { client, socket, cronjobs } = await loaded(["cron.run"], [job("a/n")]);
    const done = cronjobs.run("a/n");
    expect(socket().sent.find((r) => r.method === "cron.run")?.params).toEqual({ id: "a/n" });
    const ticket = { id: 7, conversation: 3, caller: "a", target: "a", kind: "cron", state: "running", created: 1 };
    socket().reply("cron.run", ticket);
    await settle();
    socket().reply("cron.list", [{ ...job("a/n"), last_ticket: 7 }]);
    expect(await done).toEqual(ticket);
    expect(cronjobs.list[0]?.last_ticket).toBe(7);
    client.stop();
  });

  it("passes a refusal on and keeps the list as it was", async () => {
    const { client, socket, cronjobs } = await loaded(["cron.run"], [job("a/n", false)]);
    const done = cronjobs.run("a/n");
    socket().fail("cron.run", "the job a/n is disabled");
    await expect(done).rejects.toThrow("the job a/n is disabled");
    // No reload after a refusal.
    expect(socket().sent.filter((r) => r.method === "cron.list")).toHaveLength(1);
    expect(cronjobs.list.map((j) => j.id)).toEqual(["a/n"]);
    client.stop();
  });

  it("a failed load keeps the list it had", async () => {
    const { client, socket, cronjobs } = await loaded([], [job("a/n")]);
    const done = cronjobs.refresh();
    socket().fail("cron.list", "busy");
    await expect(done).rejects.toThrow("busy");
    expect(cronjobs.list.map((j) => j.id)).toEqual(["a/n"]);
    expect(cronjobs.loaded).toBe(true);
    client.stop();
  });

  it("clear() empties the list and forgets it was loaded", async () => {
    const { client, cronjobs } = await loaded([], [job("a/n")]);
    cronjobs.clear();
    expect(cronjobs.list).toEqual([]);
    expect(cronjobs.loaded).toBe(false);
    client.stop();
  });

  it("knows the runs of a job, and only the last in a shared conversation", async () => {
    const own = { ...job("a/own"), conversation: 1, dedicated: true, last_ticket: 3 };
    const shared = { ...job("a/shared"), conversation: 2, last_ticket: 5 };
    const { client, cronjobs } = await loaded([], [own, shared]);
    const task = (id: number, conversation: number, kind = "cron") => ({
      id, conversation, kind, caller: "a", target: "a", state: "done", created: id,
    });
    const tickets = [task(1, 1), task(2, 1, "ask"), task(3, 1), task(4, 2), task(5, 2)];
    client.call = (async (method: string, params: { conversation?: number }) =>
      method === "cron.list"
        ? [own, shared]
        : tickets.filter((k) => k.conversation === params.conversation)) as typeof client.call;
    await cronjobs.load();
    expect(cronjobs.runs(own).map((r) => r.id)).toEqual([3, 1]);
    expect(cronjobs.runs(shared).map((r) => r.id)).toEqual([5]);
  });
});
