// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { toFragment } from "./markdown";

const render = (source: string) => {
  const div = document.createElement("div");
  div.append(toFragment(source));
  return div;
};

describe("chips for @ and /", () => {
  const chips = (source: string) => {
    const div = document.createElement("div");
    div.append(toFragment(source, { mentions: true }));
    return { div, texts: [...div.querySelectorAll(".mention")].map((n) => n.textContent) };
  };

  it("marks paths, bots and a leading skill, without any link", () => {
    const { div, texts } = chips("/deploy read @src/a.rs and ask @orion, please");
    expect(texts).toEqual(["/deploy", "@src/a.rs", "@orion"]);
    expect(div.querySelector("a")).toBeNull();
    expect(div.textContent?.trim()).toBe("/deploy read @src/a.rs and ask @orion, please");
  });

  it("does not mark them in code, in an email or in a link", () => {
    expect(chips("`@a` and\n\n```\n@b\n/c\n```").texts).toEqual([]);
    expect(chips("me@x.org").texts).toEqual([]);
    expect(chips("[@a](https://x.org)").texts).toEqual([]);
    expect(chips("see /etc/hosts").texts).toEqual([]);
    expect(chips("a /deploy").texts).toEqual([]);
  });

  it("is off for what a bot writes", () => {
    const div = document.createElement("div");
    div.append(toFragment("@a /b"));
    expect(div.querySelector(".mention")).toBeNull();
  });

  it("still sanitizes", () => {
    const { div, texts } = chips('@a <img src=x onerror="x()"> <script>x()</script>');
    expect(texts).toEqual(["@a"]);
    expect(div.querySelector("img, script")).toBeNull();
  });
});

describe("markdown", () => {
  it("formats text", () => {
    const div = render("**a** `b`\n\n- c");
    expect(div.querySelector("strong")?.textContent).toBe("a");
    expect(div.querySelector("li")?.textContent).toBe("c");
  });

  it("shows raw HTML as text", () => {
    const div = render('<script>x()</script>\n\ntext <img src=x onerror="x()">');
    expect(div.querySelector("script, img")).toBeNull();
    expect(div.textContent).toContain("<script>");
  });

  it("draws a fenced block line by line, highlighted, and keeps its text whole", () => {
    const code = 'fn main() {\n    let s = "a<b"; // <b>x</b>\n}';
    const div = render("```rust\n" + code + "\n```");
    const block = div.querySelector("pre code");
    expect(block?.className).toBe("language-rust");
    expect(block?.querySelectorAll(".l").length).toBe(3);
    expect(block?.querySelector(".tk-k")?.textContent).toBe("fn");
    expect(block?.querySelector(".tk-s")?.textContent).toBe('"a<b"');
    expect(block?.querySelector(".tk-c")?.textContent).toBe("// <b>x</b>");
    expect(div.querySelector("pre b")).toBeNull();
    expect(div.querySelector("pre")?.textContent).toBe(code);
  });

  it("closes a multi-line comment on each line and leaves an unknown language plain", () => {
    const div = render("```c\n/* a\nb */ int x;\n```\n\n```zzz\nif (x) <b>\n```");
    const [first, second] = [...div.querySelectorAll("pre")];
    expect(first.querySelectorAll(".l")[1].querySelector(".tk-c")?.textContent).toBe("b */");
    expect(second.querySelector("[class^=tk-]")).toBeNull();
    expect(second.textContent).toBe("if (x) <b>");
  });

  it("a fence still open (streaming) is a block", () => {
    const div = render("text\n\n```ts\nconst a = 1;\nconst b");
    expect(div.querySelectorAll("pre .l").length).toBe(2);
    expect(div.querySelector("pre")?.textContent).toBe("const a = 1;\nconst b");
  });

  it("never loads an image and only links to safe addresses", () => {
    const div = render(
      "![p](https://e.org/i.png) [a](javascript:x()) [b](https://e.org) [c](/api/x)",
    );
    expect(div.querySelector("img")).toBeNull();
    const links = [...div.querySelectorAll("a")];
    expect(links.map((a) => a.getAttribute("href"))).toEqual([
      "https://e.org/i.png",
      null,
      "https://e.org",
      null,
    ]);
    expect(links.every((a) => a.rel === "noopener noreferrer")).toBe(true);
  });
});
