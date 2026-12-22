import { describe, expect, it } from "vitest";
import type { ProcessInfo } from "../proto/ProcessInfo";
import { fakeClient, settle } from "./fake";
import { ProcessStore } from "./processes.svelte";

function process(number: number, state: ProcessInfo["state"]): ProcessInfo {
  return { number, command: `cmd ${number}`, project: "/w", bot: "coder", started: 1, state };
}

describe("ProcessStore", () => {
  it("keeps the running and unknown processes from the server", async () => {
    const { client, socket } = fakeClient();
    const processes = new ProcessStore(client);
    client.start();
    socket().onopen?.({});
    socket().reply("server.hello", {
      version: "1",
      protocol: 1,
      capabilities: ["process.list"],
      default_folder: "/w",
    });
    await settle();
    socket().reply("process.list", [
      process(1, "running"),
      process(2, "exited"),
      process(3, "stopped"),
      process(4, "running"),
      process(5, "unknown"),
    ]);
    await settle();
    expect(processes.list.map((p) => p.number)).toEqual([1, 4, 5]);
    expect(processes.running).toBe(2);
    client.stop();
  });

  it("drops a process once it is neither running nor unknown, and counts the running ones", () => {
    const { client, socket } = fakeClient();
    const processes = new ProcessStore(client);
    client.start();
    socket().accept([]);
    socket().notify("processes", { processes: [process(1, "running"), process(2, "running")] });
    expect(processes.list.map((p) => p.number)).toEqual([1, 2]);
    expect(processes.running).toBe(2);

    socket().notify("processes", { processes: [process(1, "running"), process(2, "exited")] });
    expect(processes.list.map((p) => p.number)).toEqual([1]);
    expect(processes.running).toBe(1);

    // An unknown one is kept, but is not counted as running.
    socket().notify("processes", { processes: [process(1, "unknown")] });
    expect(processes.list.map((p) => p.number)).toEqual([1]);
    expect(processes.running).toBe(0);

    socket().notify("processes", { processes: [process(1, "stopped")] });
    expect(processes.list).toEqual([]);
    expect(processes.running).toBe(0);
    client.stop();
  });

  it("restarts a process through the server", async () => {
    const { client, socket } = fakeClient();
    const processes = new ProcessStore(client);
    client.start();
    socket().accept(["process.restart"]);
    const done = processes.restart(1);
    socket().reply("process.restart", null);
    await done;
    const sent = socket().sent.at(-1);
    expect(sent?.method).toBe("process.restart");
    expect(sent?.params).toEqual({ process: 1 });
    client.stop();
  });
});
