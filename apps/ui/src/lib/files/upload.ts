// `POST /api/attachments` of docs/PROTOCOL.md. XMLHttpRequest tells how far the
// upload is, which `fetch` does not. The device cookie travels by itself.
import type { Attachment } from "../proto/Attachment";

/** The server's limit, checked before sending anything. */
export const MAX_SIZE = 100 * 1024 * 1024;
/** Files of one message, as the server counts them. */
export const MAX_FILES = 20;

/** `unreadable`: an image that could not be written without its metadata. */
export type UploadFailure =
  | "too_large"
  | "unpaired"
  | "network"
  | "refused"
  | "unreadable"
  | "heic";

export function failure(status: number): UploadFailure {
  if (status === 413) return "too_large";
  if (status === 401) return "unpaired";
  return status === 0 ? "network" : "refused";
}

/** `done` rejects with an [`UploadFailure`]; after `abort`, it never settles. */
export function upload(file: File, progress: (done: number) => void) {
  const request = new XMLHttpRequest();
  const done = new Promise<Attachment>((resolve, reject) => {
    request.upload.onprogress = (e) => e.lengthComputable && progress(e.loaded / e.total);
    request.onload = () => {
      if (request.status !== 200) return reject(failure(request.status));
      try {
        resolve(JSON.parse(request.responseText) as Attachment);
      } catch {
        reject(failure(request.status));
      }
    };
    request.onerror = () => reject(failure(0));
    request.open("POST", `/api/attachments?name=${encodeURIComponent(file.name)}`);
    request.send(file);
  });
  return { done, abort: () => request.abort() };
}

/** With a `name`, the file is downloaded under it. */
export const attachmentUrl = (id: string, name?: string) =>
  `/api/attachments/${id}${name === undefined ? "" : `?name=${encodeURIComponent(name)}`}`;
