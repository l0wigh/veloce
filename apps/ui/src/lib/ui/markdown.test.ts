// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { toFragment } from "./markdown";

const render = (source: string) => {
  const div = document.createElement("div");
  div.append(toFragment(source));
  return div;
};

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
