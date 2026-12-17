// The files attached to the message being written, per conversation. They are
// uploaded at once, and survive a visit to another screen like the typed text,
// which is kept here too.
import { HeicError, shrink } from "../files/shrink";
import { MAX_FILES, MAX_SIZE, upload, type UploadFailure } from "../files/upload";

export interface DraftFile {
  key: number;
  name: string;
  size: number;
  image: boolean;
  /** Between 0 and 1. */
  progress: number;
  /** Once uploaded. */
  id?: string;
  error?: UploadFailure;
}

export class DraftStore {
  files = $state<Record<number, DraftFile[]>>({});
  private texts = $state<Record<number, string>>({});
  private aborts = new Map<number, () => void>();
  private next = 0;

  of(conversation: number): DraftFile[] {
    return this.files[conversation] ?? [];
  }

  text(conversation: number): string {
    return this.texts[conversation] ?? "";
  }

  setText(conversation: number, text: string) {
    this.texts[conversation] = text;
  }

  /** The conversation is deleted: its number will be given to another one. */
  discard(conversation: number) {
    this.remove(
      conversation,
      this.of(conversation).map((f) => f.key),
    );
    delete this.files[conversation];
    delete this.texts[conversation];
  }

  /** `false`: some were left out, a message takes no more. */
  add(conversation: number, files: Iterable<File>): boolean {
    for (const file of files) {
      // Read back after being set: only then is it reactive.
      this.files[conversation] ??= [];
      const list = this.files[conversation];
      if (list.length >= MAX_FILES) return false;
      const key = this.next++;
      const image = /^image\/(png|jpeg|gif|webp)$/.test(file.type);
      list.push({ key, name: file.name, size: file.size, image, progress: 0 });
      void this.send(conversation, key, file);
    }
    return true;
  }

  private find(conversation: number, key: number) {
    return this.files[conversation]?.find((f) => f.key === key);
  }

  private async send(conversation: number, key: number, original: File) {
    let file: File;
    try {
      file = await shrink(original);
    } catch (e) {
      const failed = this.find(conversation, key);
      if (failed) failed.error = e instanceof HeicError ? "heic" : "unreadable";
      return;
    }
    const draft = this.find(conversation, key);
    if (!draft) return;
    draft.name = file.name;
    draft.size = file.size;
    if (file.size > MAX_SIZE) {
      draft.error = "too_large";
      return;
    }
    const { done, abort } = upload(file, (p) => {
      const current = this.find(conversation, key);
      if (current) current.progress = p;
    });
    this.aborts.set(key, abort);
    try {
      const attachment = await done;
      const current = this.find(conversation, key);
      if (!current) return;
      current.id = attachment.id;
      current.image = attachment.media_type.startsWith("image/");
    } catch (e) {
      const current = this.find(conversation, key);
      if (current) current.error = e as UploadFailure;
    } finally {
      this.aborts.delete(key);
    }
  }

  remove(conversation: number, keys: number[]) {
    for (const key of keys) {
      this.aborts.get(key)?.();
      this.aborts.delete(key);
    }
    this.files[conversation] = this.of(conversation).filter((f) => !keys.includes(f.key));
  }

  clear() {
    this.aborts.forEach((abort) => abort());
    this.aborts.clear();
    this.files = {};
    this.texts = {};
  }
}
