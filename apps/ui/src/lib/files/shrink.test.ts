import { describe, expect, it } from "vitest";
import { HeicError, MAX_SIDE, shrink, SMALL, type Picture } from "./shrink";

const HEADS: Record<string, string> = {
  "image/png": "\x89PNG\r\n\x1a\n",
  "image/jpeg": "\xff\xd8\xff",
  "image/webp": "RIFF....WEBP",
  "image/gif": "GIF89a",
};

/** A file that starts as `type` does. */
function file(type: string, size: number, name = "shot.png") {
  const bytes = new Uint8Array(size);
  bytes.set([...(HEADS[type] ?? "")].map((c) => c.charCodeAt(0)));
  return new File([bytes], name, { type });
}

/** A file starting with an `ftyp` box: major brand, then compatible ones. */
function ftyp(major: string, compatible: string[], name = "photo.heic", type = "image/heic") {
  const size = 12 + compatible.length * 4;
  const bytes = new Uint8Array(size);
  new DataView(bytes.buffer).setUint32(0, size);
  const text = (at: number, s: string) =>
    [...s].forEach((c, i) => (bytes[at + i] = c.charCodeAt(0)));
  text(4, "ftyp");
  text(8, major);
  compatible.forEach((brand, i) => text(12 + i * 4, brand));
  return new File([bytes], name, { type });
}

/** A decoder whose outputs weigh what `sizes` says, by type. */
function fake(width: number, height: number, sizes: Record<string, number>, webp = true) {
  const asked: [number, number, string][] = [];
  let closed = 0;
  const open = async (): Promise<Picture> => ({
    width,
    height,
    async encode(w, h, type) {
      asked.push([w, h, type]);
      const written = type === "image/webp" && !webp ? "image/png" : type;
      return new Blob([new Uint8Array(sizes[written] ?? 10)], { type: written });
    },
    close: () => void closed++,
  });
  return { open, asked, closed: () => closed };
}

describe("shrink", () => {
  it("leaves a GIF and other files", async () => {
    const picture = fake(800, 600, {});
    for (const f of [file("image/gif", 5e6), file("text/plain", 5e6)])
      expect(await shrink(f, picture.open)).toBe(f);
    expect(picture.asked).toEqual([]);
  });

  it("writes again an image that fits, even heavier than before", async () => {
    for (const type of ["image/jpeg", "image/png", "image/webp"]) {
      const original = file(type, 100, "a");
      const picture = fake(800, 600, { [type]: 3000 });
      const out = await shrink(original, picture.open);
      expect([out.type, out.size]).toEqual([type, 3000]);
      expect(picture.asked[0]).toEqual([800, 600, type]);
    }
  });

  it("goes by the content, not by the type told", async () => {
    const hidden = new File([await file("image/jpeg", 100).arrayBuffer()], "a.txt", {
      type: "text/plain",
    });
    const out = await shrink(hidden, fake(10, 10, { "image/jpeg": 20 }).open);
    expect([out.type, out.name, out.size]).toEqual(["image/jpeg", "a.jpg", 20]);
  });

  it("scales a screenshot down and keeps it a PNG while light", async () => {
    const picture = fake(3136, 1000, { "image/png": 2000 });
    const out = await shrink(file("image/png", 500_000), picture.open);
    expect(picture.asked).toEqual([[MAX_SIDE, 500, "image/png"]]);
    expect([out.type, out.name, out.size]).toEqual(["image/png", "shot.png", 2000]);
    expect(picture.closed()).toBe(1);
  });

  it("turns a heavy PNG into WebP, or JPEG without it", async () => {
    const sizes = { "image/webp": 300, "image/jpeg": 400 };
    const heavy = () => file("image/png", SMALL * 3);
    expect((await shrink(heavy(), fake(1000, 900, sizes).open)).name).toBe("shot.webp");
    const out = await shrink(heavy(), fake(1000, 900, sizes, false).open);
    expect([out.type, out.name]).toEqual(["image/jpeg", "shot.jpg"]);
  });

  it("refuses a HEIC photo whatever its name and type say", async () => {
    const picture = fake(800, 600, {});
    for (const major of ["heic", "heix", "mif1", "msf1", "hevc"]) {
      const hidden = ftyp(major, [major], "photo.jpg", "image/jpeg");
      await expect(shrink(hidden, picture.open)).rejects.toBeInstanceOf(HeicError);
    }
    expect(picture.asked).toEqual([]);
  });

  it("does not mistake an AVIF for a HEIC photo", async () => {
    const avif = ftyp("mif1", ["mif1", "avif"], "photo.avif", "image/avif");
    expect(await shrink(avif, fake(10, 10, {}).open)).toBe(avif);
  });

  it("leaves short files and ordinary text alone", async () => {
    const picture = fake(10, 10, {});
    for (const f of [new File(["ab"], "a.heic"), new File(["hello, world"], "a.txt")])
      expect(await shrink(f, picture.open)).toBe(f);
    expect(picture.asked).toEqual([]);
  });

  it("never sends the original of an image it cannot write again", async () => {
    for (const type of ["image/jpeg", "image/png", "image/webp"]) {
      const photo = file(type, 2000);
      await expect(shrink(photo, () => Promise.reject(new Error("broken")))).rejects.toThrow();
      const picture = fake(10, 10, {});
      const failing = async () => ({
        ...(await picture.open()),
        encode: () => Promise.reject(new Error("encoding")),
      });
      await expect(shrink(photo, failing)).rejects.toThrow("encoding");
      expect(picture.closed()).toBe(1);
    }
  });
});
