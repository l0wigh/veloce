import { describe, expect, it, vi } from "vitest";
import { HttpError } from "../../lib/rpc/http";
import {
  countdown,
  deadline,
  formatCode,
  installPlatform,
  isLocalLink,
  pairFailure,
  secretFromInput,
  takeSecret,
} from "./logic";

describe("pairing link", () => {
  it("takes the secret and clears the fragment", () => {
    const history = { state: null, replaceState: vi.fn() };
    const at = { hash: "#c=s3cr-_et", pathname: "/pair", search: "" };
    expect(takeSecret(at, history)).toBe("s3cr-_et");
    expect(history.replaceState).toHaveBeenCalledWith(null, "", "/pair");
  });

  it("leaves an ordinary address alone", () => {
    const history = { state: null, replaceState: vi.fn() };
    expect(takeSecret({ hash: "#top", pathname: "/", search: "" }, history)).toBeNull();
    expect(history.replaceState).not.toHaveBeenCalled();
  });
});

describe("typed code", () => {
  it("is formatted while typing", () => {
    expect(formatCode("ab")).toBe("AB");
    expect(formatCode("abcd2")).toBe("ABCD-2");
    expect(formatCode(" abcd 2345 9")).toBe("ABCD-2345");
  });

  it("is sent only when whole, and a pasted link gives its secret", () => {
    expect(secretFromInput("abcd2345")).toBe("ABCD-2345");
    expect(secretFromInput("abcd-23")).toBeNull();
    const url = "https://x.duckdns.org/pair#c=Zz_9";
    expect(formatCode(url)).toBe(url);
    expect(secretFromInput(url)).toBe("Zz_9");
  });
});

it("tells the failures apart", () => {
  expect(pairFailure(new HttpError(403))).toBe("refused");
  expect(pairFailure(new HttpError(429))).toBe("too_many");
  expect(pairFailure(new HttpError(500))).toBe("failed");
  expect(pairFailure(new TypeError("Failed to fetch"))).toBe("offline");
});

it("counts down, even with a wrong clock", () => {
  const now = 1_000_000_000;
  expect(deadline(now / 1000 + 200, now)).toBe(now + 200_000);
  expect(deadline(now / 1000 - 3600, now)).toBe(now + 300_000);
  expect(deadline(now / 1000 + 3600, now)).toBe(now + 300_000);
  expect(countdown(245_000)).toBe("4:05");
  expect(countdown(-1)).toBe("0:00");
});

it("knows a link that only this computer can open", () => {
  expect(isLocalLink("http://127.0.0.1:7878/pair#c=a")).toBe(true);
  expect(isLocalLink("http://[::1]:7878/pair#c=a")).toBe(true);
  expect(isLocalLink("https://x.duckdns.org/pair#c=a")).toBe(false);
});

it("suggests the home screen on phones only", () => {
  expect(installPlatform("Mozilla/5.0 (Linux; Android 15)", 5, false)).toBe("android");
  expect(installPlatform("Mozilla/5.0 (iPhone; CPU iPhone OS 18)", 5, false)).toBe("ios");
  expect(installPlatform("Mozilla/5.0 (Macintosh)", 5, false)).toBe("ios");
  expect(installPlatform("Mozilla/5.0 (Macintosh)", 0, false)).toBeNull();
  expect(installPlatform("Mozilla/5.0 (Linux; Android 15)", 5, true)).toBeNull();
});
