// The reply of a bot, cut into sentences to be said.

/** A line of Markdown as one would read it out loud; empty if there is nothing to say. */
export function speakable(_markdown: string): string {
  throw new Error("lot C");
}

/** Fed with a reply as it is written, gives its sentences as soon as they are whole. */
export class SentenceCutter {
  push(_text: string): string[] {
    throw new Error("lot C");
  }
  /** The reply is over: what is left. */
  end(): string[] {
    throw new Error("lot C");
  }
}
