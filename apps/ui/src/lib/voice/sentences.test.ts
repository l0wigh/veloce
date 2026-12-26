import { describe, expect, it } from "vitest";
import { SentenceCutter, speakable } from "./sentences";

/** Fed letter by letter, as a slow model writes; the pieces must not matter. */
function cut(text: string, size = 1): string[] {
  const cutter = new SentenceCutter();
  const out: string[] = [];
  for (let i = 0; i < text.length; i += size) out.push(...cutter.push(text.slice(i, i + size)));
  return [...out, ...cutter.end()];
}

describe("speakable", () => {
  it("keeps the words and drops the marks", () => {
    expect(speakable("**Bonjour** _Thomas_, lance `cargo test` : [la doc](https://x.org/a_b)")).toBe(
      "Bonjour Thomas, lance cargo test : la doc",
    );
    expect(speakable("## Titre")).toBe("Titre");
    expect(speakable("- un point")).toBe("un point");
    expect(speakable("12. un point")).toBe("un point");
    expect(speakable("> cité")).toBe("cité");
    expect(speakable("~~non~~ oui")).toBe("non oui");
  });
  it("drops what nobody wants to hear", () => {
    expect(speakable("Voilà 🎉 !")).toBe("Voilà !");
    expect(speakable("Vois https://example.org/a/b?c=1 pour la suite")).toBe("Vois pour la suite");
    expect(speakable("![capture](x.png)")).toBe("");
    expect(speakable("---")).toBe("");
    expect(speakable("|---|:-:|")).toBe("");
    expect(speakable("| Lot | État |")).toBe("Lot, État");
  });
  it("leaves plain text alone", () => {
    for (const text of ["2 * 3 = 6 et 4 * 5", "snake_case_name", "L'été, c'est à 30 % !", "a < b"]) {
      expect(speakable(text)).toBe(text);
    }
  });
});

describe("SentenceCutter", () => {
  it("gives a sentence as soon as it is known to be over", () => {
    const cutter = new SentenceCutter();
    expect(cutter.push("Oui, c'est fait")).toEqual([]);
    expect(cutter.push(".")).toEqual([]);
    expect(cutter.push(" Il")).toEqual(["Oui, c'est fait."]);
    expect(cutter.push(" reste deux points")).toEqual([]);
    expect(cutter.end()).toEqual(["Il reste deux points"]);
    expect(cutter.end()).toEqual([]);
  });
  it.each([1, 3, 1000])("cuts at the end of sentences and of lines (by %i)", (size) => {
    expect(cut("Prêt ? Oui ! On y va… Bien.\n\nAprès\n- un\n- deux\n", size)).toEqual([
      "Prêt ?", "Oui !", "On y va…", "Bien.", "Après", "un", "deux",
    ]);
  });
  it.each([1, 1000])("does not cut inside numbers, versions and short forms (by %i)", (size) => {
    const text = "La version 0.14.4 pèse 3.5 Mo, dit M. Dupont. Voir etc. et p. ex. le reste.";
    expect(cut(text, size)).toEqual([
      "La version 0.14.4 pèse 3.5 Mo, dit M. Dupont.",
      "Voir etc. et p. ex. le reste.",
    ]);
  });
  it.each([1, 7, 1000])("skips blocks of code, whatever is in them (by %i)", (size) => {
    const text = "Voici.\n```rust\nfn main() { a. b }\n# Titre\n```\nC'est tout.\n";
    expect(cut(text, size)).toEqual(["Voici.", "C'est tout."]);
    // Never closed: nothing of it is said.
    expect(cut("Avant.\n```\nlet a. b\n", size)).toEqual(["Avant."]);
  });
  it("cuts a sentence without end at a comma", () => {
    const long = Array.from({ length: 40 }, (_, i) => `morceau numéro ${i}`).join(", ");
    const pieces = cut(long);
    expect(pieces.length).toBeGreaterThan(2);
    for (const piece of pieces) expect(piece.length).toBeLessThanOrEqual(260);
    expect(pieces.join(" ").replace(/,/g, "").replace(/\s+/g, " ")).toBe(long.replace(/,/g, ""));
  });
  it("gives what looks over when the writing stops, once", () => {
    const paused = (text: string) => {
      const cutter = new SentenceCutter();
      cutter.push(text);
      return cutter.pause();
    };
    expect(paused("C'est fait.")).toEqual(["C'est fait."]);
    expect(paused("**C'est fait !**")).toEqual(["C'est fait !"]);
    for (const text of ["C'est fa", "La version 0.", "1.", "Voir M.", "| a.", "```\nlet a.", "```a."]) {
      expect(paused(text)).toEqual([]);
    }
    const cutter = new SentenceCutter();
    cutter.push("Un.");
    expect(cutter.pause()).toEqual(["Un."]);
    expect(cutter.pause()).toEqual([]);
    expect([...cutter.push(" Deux.\n- trois"), ...cutter.end()]).toEqual(["Deux.", "trois"]);
  });
  it("says nothing of what is empty once cleaned", () => {
    expect(cut("🎉.\n---\n**\n \n")).toEqual([]);
  });
});
