// Images are reduced in the browser before being uploaded: a model reads no more
// than this, and a phone photo weighs megabytes.

/** Longest side of an image sent. */
export const MAX_SIDE = 1568;
/** Up to this, an image that already fits is left alone, and a PNG stays a PNG. */
export const SMALL = 1024 * 1024;
const QUALITY = 0.85;

/** A decoded image. */
export interface Picture {
  width: number;
  height: number;
  /** The browser may answer with another type than the one asked for. */
  encode(width: number, height: number, type: string, quality: number): Promise<Blob>;
  close(): void;
}

const EXTENSIONS: Record<string, string> = {
  "image/png": "png",
  "image/jpeg": "jpg",
  "image/webp": "webp",
};

async function decode(file: Blob): Promise<Picture> {
  const bitmap = await createImageBitmap(file);
  return {
    width: bitmap.width,
    height: bitmap.height,
    encode(width, height, type, quality) {
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
      const context = canvas.getContext("2d")!;
      // JPEG has no transparency: it would turn black.
      if (type === "image/jpeg") {
        context.fillStyle = "#fff";
        context.fillRect(0, 0, width, height);
      }
      context.imageSmoothingQuality = "high";
      context.drawImage(bitmap, 0, 0, width, height);
      return new Promise((resolve, reject) =>
        canvas.toBlob((b) => (b ? resolve(b) : reject(new Error("encoding"))), type, quality),
      );
    },
    close: () => bitmap.close(),
  };
}

/**
 * The file to upload: smaller if it can be, else the original. A GIF, which may
 * move, and anything that is not an image are never touched.
 */
export async function shrink(file: File, open = decode): Promise<File> {
  if (!(file.type in EXTENSIONS)) return file;
  let picture: Picture | undefined;
  try {
    picture = await open(file);
    const scale = Math.min(1, MAX_SIDE / Math.max(picture.width, picture.height));
    if (scale === 1 && file.size <= SMALL) return file;
    const width = Math.max(1, Math.round(picture.width * scale));
    const height = Math.max(1, Math.round(picture.height * scale));
    const encode = (type: string) => picture!.encode(width, height, type, QUALITY);

    // A screenshot stays sharp as long as it is light.
    let blob = file.type === "image/png" && scale < 1 ? await encode("image/png") : null;
    if (!blob || blob.size > SMALL) {
      blob = await encode(file.type === "image/jpeg" ? "image/jpeg" : "image/webp");
      // Not every browser writes WebP.
      if (blob.type !== "image/webp") blob = await encode("image/jpeg");
    }
    const extension = EXTENSIONS[blob.type];
    if (!extension || blob.size >= file.size) return file;
    const name =
      blob.type === file.type ? file.name : `${file.name.replace(/\.[^.]*$/, "")}.${extension}`;
    return new File([blob], name, { type: blob.type });
  } catch {
    return file;
  } finally {
    picture?.close();
  }
}
