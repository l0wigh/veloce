// Model output is untrusted: it may try to run a script, which here could
// approve commands. No raw HTML, then DOMPurify on what the parser produced.
import createDOMPurify from "dompurify";
import { Marked } from "marked";
import { highlight } from "./highlight";

const escape = (text: string) =>
  text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

const SAFE_LINK = /^(https?:|mailto:)/i;

const marked = new Marked({
  gfm: true,
  breaks: true,
  renderer: {
    // Shown as written.
    html: ({ text }) => escape(text),
    // One span per line, for the numbers; the class tells the language.
    code: ({ text, lang }) => {
      const name = (lang ?? "").trim().split(/\s+/)[0].toLowerCase().replace(/[^\w+#.-]/g, "");
      const body = highlight(text.replace(/\n$/, ""), name);
      return `<pre><code${name ? ` class="language-${name}"` : ""}>${body}</code></pre>\n`;
    },
    // A remote image would tell its server that the message was read.
    image: ({ href, text }) =>
      SAFE_LINK.test(href) ? `<a href="${escape(href)}">${escape(text || href)}</a>` : escape(text),
  },
});

export function toHtml(source: string): string {
  return marked.parse(source, { async: false });
}

let purify: ReturnType<typeof createDOMPurify> | undefined;

// `@path`, `@bot` after a space or at the start; the path may end with a sentence's mark.
const MENTION = /(^|\s)(@[^\s@]*[^\s@.,;:!?)\]}'"])/g;
const SKILL = /^\/[\w-]+(?=\s|$)/;

/**
 * `@path`, `@bot` and a leading `/skill` as chips: plain text in a span, no link. Not in
 * code, in a block or inline, nor in a link. It runs after DOMPurify and builds its nodes
 * with `textContent` only, so it adds nothing the sanitizer has not seen.
 */
function chips(root: DocumentFragment) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const texts: Text[] = [];
  for (let n = walker.nextNode(); n; n = walker.nextNode()) texts.push(n as Text);
  const first = texts[0];
  for (const node of texts) {
    if (node.parentElement?.closest("code, pre, a")) continue;
    const text = node.data;
    const cuts: [number, number][] = [];
    // The skill is the very first thing of the message.
    const skill = node === first && !node.previousSibling ? SKILL.exec(text) : null;
    if (skill) cuts.push([0, skill[0].length]);
    for (const m of text.matchAll(MENTION)) {
      const from = (m.index ?? 0) + m[1].length;
      if (cuts.some(([a, b]) => from < b && from + m[2].length > a)) continue;
      // After an inline element or a word that ends it, not at a boundary.
      if (from === 0 && node.previousSibling && node.previousSibling.nodeName !== "BR") continue;
      cuts.push([from, from + m[2].length]);
    }
    if (!cuts.length) continue;
    cuts.sort((a, b) => a[0] - b[0]);
    const out = document.createDocumentFragment();
    let at = 0;
    for (const [a, b] of cuts) {
      if (a > at) out.append(text.slice(at, a));
      const chip = document.createElement("span");
      chip.className = "mention";
      chip.textContent = text.slice(a, b);
      out.append(chip);
      at = b;
    }
    if (at < text.length) out.append(text.slice(at));
    node.replaceWith(out);
  }
}

/**
 * Ready to be appended to the page; nothing goes through `innerHTML`.
 * `mentions`: the text of the human, where `@` and `/` name things.
 */
export function toFragment(source: string, options: { mentions?: boolean } = {}): DocumentFragment {
  if (!purify) {
    // Its own instance, so that the hook concerns nothing else.
    purify = createDOMPurify(window);
    purify.addHook("afterSanitizeAttributes", (node) => {
      if (node.tagName !== "A") return;
      if (!SAFE_LINK.test(node.getAttribute("href") ?? "")) node.removeAttribute("href");
      node.setAttribute("rel", "noopener noreferrer");
      node.setAttribute("target", "_blank");
    });
  }
  const clean = purify.sanitize(toHtml(source), {
    RETURN_DOM_FRAGMENT: true,
    ALLOWED_TAGS: [
      ..."a blockquote br code del em h1 h2 h3 h4 h5 h6 hr li ol p pre span strong".split(" "),
      ..."table tbody td th thead tr ul input".split(" "),
    ],
    ALLOWED_ATTR: ["href", "title", "class", "align", "start", "type", "checked", "disabled"],
    ALLOW_DATA_ATTR: false,
  }) as DocumentFragment;
  if (options.mentions) chips(clean);
  return clean;
}
