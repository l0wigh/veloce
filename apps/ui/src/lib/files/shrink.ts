// Images are reduced in the browser before being uploaded: a model reads no more
// than this, and a phone photo weighs megabytes.

/** Longest side of an image sent. */
export const MAX_SIDE = 1568;
/** Up to this, a PNG stays a PNG. */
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
  // Turned as its metadata says, which will not survive.
  const bitmap = await createImageBitmap(file, { imageOrientation: "from-image" });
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

/** Brands of the HEIF family a phone writes for its photos. */
const HEIC_BRANDS = ["heic", "heix", "heim", "heis", "hevc", "hevx", "hevm", "hevs", "mif1", "msf1"];
/** An AVIF may share `mif1`; it is told by these, later in the same box. */
const AVIF_BRANDS = ["avif", "avis"];

/** A HEIC/HEIF photo: kept aside, it holds a location no model can read. */
export class HeicError extends Error {
  constructor() {
    super("HEIC images are not supported");
    this.name = "HeicError";
  }
}

function text(bytes: Uint8Array, from: number, to: number): string {
  return String.fromCharCode(...bytes.slice(from, to));
}

/** Told by the `ftyp` box, not by the name nor the type announced. */
async function heic(file: Blob, head: Uint8Array): Promise<boolean> {
  if (head.length < 12 || text(head, 4, 8) !== "ftyp") return false;
  if (!HEIC_BRANDS.includes(text(head, 8, 12))) return false;
  const size = new DataView(head.buffer, head.byteOffset).getUint32(0);
  const end = Math.min(size || file.size, file.size);
  const box = new Uint8Array(await file.slice(0, end).arrayBuffer());
  for (let at = 12; at + 4 <= box.length; at += 4)
    if (AVIF_BRANDS.includes(text(box, at, at + 4))) return false;
  return true;
}

/** From the first bytes, as the server tells them: neither name nor type is believed. */
async function kind(file: Blob): Promise<string | undefined> {
  const bytes = new Uint8Array(await file.slice(0, 12).arrayBuffer());
  const head = String.fromCharCode(...bytes);
  if (head.startsWith("\x89PNG\r\n\x1a\n")) return "image/png";
  if (head.startsWith("\xff\xd8\xff")) return "image/jpeg";
  if (head.startsWith("RIFF") && head.slice(8) === "WEBP") return "image/webp";
  if (await heic(file, bytes)) throw new HeicError();
  return undefined;
}

/**
 * The file to upload. A JPEG, PNG or WebP is always written again, upright and
 * reduced if need be: a camera leaves its position in them. Rejects if that
 * cannot be done, so that the original is never sent unsaid. A HEIC/HEIF
 * photo is refused with a {@link HeicError}, whatever it is named. A GIF,
 * which may move, and what is not one of these images are never touched.
 */
export async function shrink(file: File, open = decode): Promise<File> {
  const type = await kind(file);
  if (!type) return file;
  const picture = await open(file);
  try {
    const scale = Math.min(1, MAX_SIDE / Math.max(picture.width, picture.height));
    const width = Math.max(1, Math.round(picture.width * scale));
    const height = Math.max(1, Math.round(picture.height * scale));
    const encode = (type: string) => picture.encode(width, height, type, QUALITY);

    let blob: Blob;
    if (type === "image/jpeg") blob = await encode("image/jpeg");
    else {
      // A screenshot stays sharp as long as it is light.
      const exact =
        type === "image/png" && (scale < 1 || file.size <= SMALL)
          ? await encode("image/png")
          : null;
      if (exact && exact.size <= SMALL) blob = exact;
      else {
        blob = await encode("image/webp");
        // Not every browser writes WebP.
        if (blob.type !== "image/webp") blob = await encode("image/jpeg");
        if (exact && exact.size <= blob.size) blob = exact;
      }
    }
    const extension = EXTENSIONS[blob.type];
    if (!extension) throw new Error("encoding");
    const name =
      blob.type === file.type ? file.name : `${file.name.replace(/\.[^.]*$/, "")}.${extension}`;
    return new File([blob], name, { type: blob.type });
  } finally {
    picture.close();
  }
}
