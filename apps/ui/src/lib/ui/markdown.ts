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

/** Ready to be appended to the page; nothing goes through `innerHTML`. */
export function toFragment(source: string): DocumentFragment {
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
  return purify.sanitize(toHtml(source), {
    RETURN_DOM_FRAGMENT: true,
    ALLOWED_TAGS: [
      ..."a blockquote br code del em h1 h2 h3 h4 h5 h6 hr li ol p pre span strong".split(" "),
      ..."table tbody td th thead tr ul input".split(" "),
    ],
    ALLOWED_ATTR: ["href", "title", "class", "align", "start", "type", "checked", "disabled"],
    ALLOW_DATA_ATTR: false,
  }) as DocumentFragment;
}
