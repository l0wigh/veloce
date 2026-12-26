// The reply of a bot, cut into sentences to be said.

/** A sentence longer than this is cut at a comma. */
const LONGEST = 250;
/** Words whose period does not end a sentence. */
const SHORT = new Set(["m", "mm", "mme", "mlle", "mr", "mrs", "ms", "dr", "pr", "st", "p", "ex", "cf", "vs", "env", "e.g", "i.e"]);
const FENCE = /^\s*(```|~~~)/;

/** `start`: the text begins its line, so it may carry the mark of a list or a title. */
function clean(text: string, start: boolean): string {
  if (/^[\s|:*_-]*(---|\*\*\*|___)[\s|:*_-]*$/.test(text)) return "";
  let line = text;
  if (start) {
    line = line.replace(/^\s*(>\s*)+/, "").replace(/^\s*(#{1,6}|[-*+]|\d+[.)])\s+/, "").replace(/^\[[ xX]\]\s+/, "");
    if (/^\s*\|/.test(line)) {
      line = line.split("|").map((cell) => cell.trim()).filter(Boolean).join(", ");
    }
  }
  const code: string[] = [];
  return (
    line
      // What is inside backticks is not Markdown.
      .replace(/`([^`]*)`/g, (_, inside: string) => `\u0000${code.push(inside) - 1}\u0000`)
      .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
      .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
      .replace(/<?https?:\/\/[^\s<>)]*[^\s<>).,;:!?]>?/g, "")
      .replace(/(\*\*|__|~~)(?=\S)(.*?\S)\1/g, "$2")
      .replace(/(?<![\p{L}\p{N}*])\*(?![\s*])([^*]*[^\s*])\*(?![\p{L}\p{N}*])/gu, "$1")
      .replace(/(?<![\p{L}\p{N}_])_(?![\s_])([^_]*[^\s_])_(?![\p{L}\p{N}_])/gu, "$1")
      // Pairs whose other half is in another sentence.
      .replace(/\*\*|__|~~|`/g, "")
      .replace(/\u0000(\d+)\u0000/g, (_, i: string) => code[Number(i)] ?? "")
      .replace(/[\p{Extended_Pictographic}\u{FE0F}\u{200D}\u{20E3}\u{1F1E6}-\u{1F1FF}\u{1F3FB}-\u{1F3FF}]/gu, "")
      .replace(/[ \t]{2,}/g, " ")
      .trim()
      // Nothing left but punctuation: nothing to say.
      .replace(/^[^\p{L}\p{N}]*$/u, "")
  );
}

/** A line of Markdown as one would read it out loud; empty if there is nothing to say. */
export function speakable(markdown: string): string {
  return clean(markdown, true);
}

/** Where the first sentence of `text` ends, if it is known to be over. */
function sentenceEnd(text: string, start: boolean): number | null {
  for (const match of text.matchAll(/[.!?…]+[)\]"'»”*_~`]*(?=\s+(\S))/g)) {
    if (match[0].startsWith(".")) {
      const before = text.slice(0, match.index);
      const word = /[\p{L}.]*$/u.exec(before)?.[0] ?? "";
      if (/^\p{Ll}/u.test(match[1])) continue;
      if (SHORT.has(word.toLowerCase()) || /^\p{Lu}$/u.test(word)) continue;
      // The number of a list.
      if (start && /^[\s>#*-]*\d+$/.test(before)) continue;
    }
    return match.index + match[0].length;
  }
  return null;
}

/** Where to cut a text which is too long. */
function breath(text: string): number {
  const head = text.slice(0, LONGEST);
  const comma = Math.max(head.lastIndexOf(", "), head.lastIndexOf("; "), head.lastIndexOf(": "));
  if (comma > 0) return comma + 1;
  const space = head.lastIndexOf(" ");
  return space > 0 ? space : LONGEST;
}

/** Fed with a reply as it is written, gives its sentences as soon as they are whole. */
export class SentenceCutter {
  /** The line being written, without what was already given. */
  #line = "";
  /** Part of this line was already given. */
  #begun = false;
  #code = false;

  push(text: string): string[] {
    const out: string[] = [];
    this.#line += text;
    for (let at = this.#line.indexOf("\n"); at >= 0; at = this.#line.indexOf("\n")) {
      const rest = this.#line.slice(at + 1);
      this.#line = this.#line.slice(0, at);
      this.#finish(out);
      this.#line = rest;
    }
    // A fence or a row of a table is only known once whole.
    if (!this.#code && (this.#begun || !/^\s*(```|~~~|\|)/.test(this.#line))) this.#cut(out);
    return out;
  }

  /** Nothing more is written for now: what is left, if it looks like a whole sentence. */
  pause(): string[] {
    const line = this.#line.trimEnd();
    if (this.#code || (!this.#begun && /^\s*(```|~~~|\|)/.test(line))) return [];
    const word = /([\p{L}\p{N}.]*)[.!?…]+[)\]"'»”*_~`]*$/u.exec(line)?.[1];
    if (word === undefined) return [];
    // "0." may become "0.14", and "M." wants a name.
    if (/\.[)\]"'»”*_~`]*$/.test(line) && (/\p{N}$/u.test(word) || /^\p{Lu}$/u.test(word) || SHORT.has(word.toLowerCase()))) return [];
    const out: string[] = [];
    this.#give(line, out);
    this.#line = "";
    this.#begun = true;
    return out;
  }

  /** The reply is over: what is left. */
  end(): string[] {
    const out: string[] = [];
    this.#finish(out);
    this.#code = false;
    return out;
  }

  #finish(out: string[]) {
    if (!this.#begun && FENCE.test(this.#line)) {
      this.#code = !this.#code;
    } else if (!this.#code) {
      this.#cut(out);
      this.#give(this.#line, out);
    }
    this.#line = "";
    this.#begun = false;
  }

  /** Gives the sentences already over. */
  #cut(out: string[]) {
    for (;;) {
      let at = sentenceEnd(this.#line, !this.#begun);
      if ((at ?? this.#line.length) > LONGEST) at = breath(this.#line);
      if (at === null) return;
      this.#give(this.#line.slice(0, at), out);
      this.#line = this.#line.slice(at).trimStart();
      this.#begun = true;
    }
  }

  #give(text: string, out: string[]) {
    const said = clean(text, !this.#begun);
    if (said) out.push(said);
  }
}
