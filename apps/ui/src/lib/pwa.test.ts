import { afterEach, describe, expect, it, vi } from "vitest";

async function load() {
  vi.resetModules();
  return await import("./pwa");
}

function fakeWorker({ controller = true } = {}) {
  const listeners = new Set<() => void>();
  const update = vi.fn(async () => {});
  const register = vi.fn(async () => ({ update }));
  const serviceWorker = {
    controller: controller ? {} : null,
    addEventListener: (_: string, fn: () => void) => listeners.add(fn),
    register,
    getRegistration: vi.fn(async () => ({ update })),
  };
  const reload = vi.fn();
  vi.stubGlobal("navigator", { serviceWorker });
  vi.stubGlobal("window", {});
  vi.stubGlobal("location", { reload });
  const change = () => listeners.forEach((fn) => fn());
  return { update, register, reload, change, serviceWorker };
}

function noWorker() {
  vi.stubGlobal("navigator", {});
  vi.stubGlobal("window", {});
  vi.stubGlobal("location", { reload: vi.fn() });
}

describe("service worker", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("reloads once when a new worker takes over an existing page", async () => {
    const sw = fakeWorker();
    const pwa = await load();
    pwa.registerServiceWorker();
    await sw.register.mock.results[0]!.value;
    sw.change();
    sw.change();
    expect(sw.reload).toHaveBeenCalledTimes(1);
  });

  it("does not reload on the first install", async () => {
    const sw = fakeWorker({ controller: false });
    const pwa = await load();
    pwa.registerServiceWorker();
    await sw.register.mock.results[0]!.value;
    sw.change();
    expect(sw.reload).not.toHaveBeenCalled();
  });

  it("checks for an update silently", async () => {
    const sw = fakeWorker();
    const pwa = await load();
    pwa.registerServiceWorker();
    await sw.register.mock.results[0]!.value;
    pwa.checkForUpdate();
    await Promise.resolve();
    expect(sw.update).toHaveBeenCalledTimes(1);

    sw.update.mockRejectedValueOnce(new Error("offline"));
    pwa.checkForUpdate();
    await Promise.resolve();
  });

  it("does nothing without a service worker", async () => {
    noWorker();
    const pwa = await load();
    expect(() => pwa.registerServiceWorker()).not.toThrow();
    expect(() => pwa.checkForUpdate()).not.toThrow();
  });

  it("loads the new interface once when the server changed version", async () => {
    const sw = fakeWorker();
    const worker = { update: sw.update, installing: null as object | null, waiting: null };
    sw.register.mockImplementation(async () => worker);
    const pwa = await load();
    pwa.registerServiceWorker();
    await sw.register.mock.results[0]!.value;

    // A new worker is installing: it reloads when it takes over, not before.
    vi.useFakeTimers();
    worker.installing = {};
    pwa.reloadForNewVersion();
    await Promise.resolve();
    await Promise.resolve();
    expect(sw.reload).not.toHaveBeenCalled();
    sw.change();
    vi.runAllTimers();
    expect(sw.reload).toHaveBeenCalledTimes(1);
    vi.useRealTimers();
  });

  it("loads it at once without a worker", async () => {
    noWorker();
    const pwa = await load();
    pwa.reloadForNewVersion();
    expect(location.reload).toHaveBeenCalledTimes(1);
  });
});
