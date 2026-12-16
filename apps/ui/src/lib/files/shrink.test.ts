import { describe, expect, it } from "vitest";
import { MAX_SIDE, shrink, SMALL, type Picture } from "./shrink";

const file = (type: string, size: number, name = "shot.png") =>
  new File([new Uint8Array(size)], name, { type });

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
  it("leaves a small image that fits, a GIF and other files", async () => {
    const picture = fake(800, 600, {});
    for (const f of [file("image/png", 100), file("image/gif", 5e6), file("text/plain", 5e6)])
      expect(await shrink(f, picture.open)).toBe(f);
    expect(picture.asked).toEqual([]);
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

  it("sends the original when the result is not smaller or cannot be made", async () => {
    const photo = file("image/jpeg", 2000, "a.jpg");
    expect(await shrink(photo, fake(4000, 3000, { "image/jpeg": 3000 }).open)).toBe(photo);
    expect(await shrink(photo, () => Promise.reject(new Error("not an image")))).toBe(photo);
  });
});
