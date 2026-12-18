import { describe, expect, it } from "vitest";
import { highlight, known } from "./highlight";

/** `[class, text]` of each colored piece. */
const pieces = (code: string, lang: string) =>
  [...highlight(code, lang).matchAll(/<span class="tk-(\w+)">([^<]*)<\/span>/g)].map((m) => [
    m[1],
    m[2],
  ]);

describe("highlight", () => {
  it("knows the common languages and their usual names", () => {
    for (const l of "rust ts js tsx python py bash sh shell json toml yaml yml html css diff sql go c cpp".split(" "))
      expect(known(l), l).toBe(true);
    expect(known("brainfuck")).toBe(false);
  });

  it("colors by language", () => {
    expect(pieces("let x = 42; // n", "rust")).toEqual([
      ["k", "let"],
      ["n", "42"],
      ["c", "// n"],
    ]);
    expect(pieces('{"a": [1, true]}', "json")).toEqual([
      ["p", "&#34;a&#34;"],
      ["n", "1"],
      ["n", "true"],
    ]);
    expect(pieces("echo $HOME # x", "bash")).toEqual([
      ["k", "echo"],
      ["v", "$HOME"],
      ["c", "# x"],
    ]);
    expect(pieces("name = 'x'\n[a.b]", "toml")).toEqual([
      ["p", "name"],
      ["s", "&#39;x&#39;"],
      ["p", "[a.b]"],
    ]);
    expect(pieces("-a\n+b\n context", "diff")).toEqual([
      ["del", "-a"],
      ["add", "+b"],
    ]);
    expect(pieces('<a href="x">', "html")).toEqual([
      ["k", "&#60;a"],
      ["a", "href"],
      ["s", "&#34;x&#34;"],
    ]);
  });

  it("escapes everything and gives one balanced span per line", () => {
    const html = highlight("<script>alert(1)</script>\n/* a\nb */", "js");
    expect(html).not.toContain("<script");
    expect(html.split("\n").length).toBe(3);
    for (const line of html.split("\n")) {
      expect(line.startsWith('<span class="l">') && line.endsWith("</span>")).toBe(true);
      expect(line.match(/<span/g)?.length).toBe(line.match(/<\/span>/g)?.length);
    }
  });

  it("does not stop on odd input", () => {
    for (const lang of ["rust", "json", "yaml", "html", "bash", "sql", "diff"])
      for (const code of ['"open', "'", "/*", "<", "<!--", "${", "", "\n\n", "\\"])
        expect(() => highlight(code, lang), `${lang} ${code}`).not.toThrow();
  });
});
