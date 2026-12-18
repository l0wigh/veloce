// A small syntax highlighter, written here so that nothing is fetched and the
// package stays light: a scanner with a word list per language, no grammar.
// It is meant to be readable, not exact. What it cannot tell stays plain.
//
// `highlight` returns safe HTML: every piece of the code is escaped, and the
// only tags are `<span class="l">` (a line) and `<span class="tk-…">`.

type Lang = {
  keywords?: string;
  /** true, false, null… */
  literals?: string;
  /** Words that begin a comment up to the end of the line. */
  line?: string[];
  block?: [string, string][];
  /** Characters that quote a string. */
  quotes?: string;
  /** Case does not matter for words. */
  nocase?: boolean;
  /** `Name` and `NAME` are types and constants. */
  capitals?: boolean;
  /** `$name` and `${name}`. */
  dollar?: boolean;
  /** A word at the start of a line followed by this is a key. */
  key?: RegExp;
  /** A string followed by `:` is a key. */
  jsonKeys?: boolean;
};

const C_LIKE = ["//"];
const C_BLOCK: [string, string][] = [["/*", "*/"]];

const JS =
  "as async await break case catch class const continue debugger default delete do else enum export extends " +
  "finally for from function if implements import in instanceof interface let new of package private protected " +
  "public readonly return static super switch this throw try type typeof var void while with yield abstract declare " +
  "namespace satisfies keyof";

const LANGS: Record<string, Lang> = {
  js: {
    keywords: JS,
    literals: "true false null undefined NaN Infinity",
    line: C_LIKE,
    block: C_BLOCK,
    quotes: "\"'`",
    capitals: true,
  },
  rust: {
    keywords:
      "as async await break const continue crate dyn else enum extern fn for if impl in let loop match mod move mut " +
      "pub ref return self Self static struct super trait type unsafe use where while",
    literals: "true false None Some Ok Err",
    line: C_LIKE,
    block: C_BLOCK,
    quotes: '"',
    capitals: true,
  },
  python: {
    keywords:
      "and as assert async await break class continue def del elif else except finally for from global if import in " +
      "is lambda nonlocal not or pass raise return try while with yield match case self",
    literals: "True False None",
    line: ["#"],
    quotes: "\"'",
    capitals: true,
  },
  bash: {
    keywords:
      "if then else elif fi for while until do done case esac in function select time return exit export local " +
      "readonly declare unset source alias set cd echo sudo",
    literals: "true false",
    line: ["#"],
    quotes: "\"'`",
    dollar: true,
  },
  json: { literals: "true false null", quotes: '"', jsonKeys: true },
  toml: {
    literals: "true false",
    line: ["#"],
    quotes: "\"'",
    key: /^[ \t]*(\[[^\]\n]*\]|[\w.\-"']+(?=[ \t]*=))/,
  },
  yaml: {
    literals: "true false null yes no on off",
    line: ["#"],
    quotes: "\"'",
    key: /^[ \t]*(?:-[ \t]+)?([\w.\-/"']+(?=[ \t]*:(?:[ \t]|$)))/,
  },
  css: {
    keywords: "important media import supports keyframes font-face charset",
    line: [],
    block: C_BLOCK,
    quotes: "\"'",
    key: /^[ \t]*(-{0,2}[a-z][\w-]*(?=[ \t]*:))/i,
  },
  sql: {
    keywords:
      "select from where insert into values update set delete create table drop alter add index primary key foreign " +
      "references join left right inner outer full on group by order having limit offset as and or not in is like " +
      "between exists union all distinct case when then else end begin commit rollback with default unique check " +
      "view trigger if pragma asc desc",
    literals: "null true false",
    line: ["--"],
    block: C_BLOCK,
    quotes: "\"'`",
    nocase: true,
  },
  go: {
    keywords:
      "break case chan const continue default defer else fallthrough for func go goto if import interface map " +
      "package range return select struct switch type var",
    literals: "true false nil iota",
    line: C_LIKE,
    block: C_BLOCK,
    quotes: "\"'`",
    capitals: true,
  },
  c: {
    keywords:
      "auto break case const continue default do else enum extern for goto if inline register restrict return " +
      "sizeof static struct switch typedef union volatile while class namespace template typename public private " +
      "protected virtual new delete using operator this try catch throw constexpr override final " +
      "int long short char float double void unsigned signed bool size_t uint8_t uint16_t uint32_t uint64_t " +
      "int8_t int16_t int32_t int64_t",
    literals: "true false NULL nullptr",
    line: C_LIKE,
    block: C_BLOCK,
    quotes: "\"'",
    capitals: true,
  },
  java: {
    keywords:
      "abstract assert boolean break byte case catch char class const continue default do double else enum extends " +
      "final finally float for if implements import instanceof int interface long native new package private " +
      "protected public return short static super switch synchronized this throw throws try void volatile while var",
    literals: "true false null",
    line: C_LIKE,
    block: C_BLOCK,
    quotes: "\"'",
    capitals: true,
  },
};

/** What people write after the three backticks → a key of `LANGS` (or a special one). */
const ALIASES: Record<string, string> = {
  js: "js", javascript: "js", jsx: "js", mjs: "js", cjs: "js", ts: "js", typescript: "js", tsx: "js",
  svelte: "html", rs: "rust", rust: "rust",
  py: "python", python: "python", python3: "python",
  sh: "bash", bash: "bash", shell: "bash", zsh: "bash", console: "bash", fish: "bash",
  json: "json", jsonc: "json", json5: "json", toml: "toml", yaml: "yaml", yml: "yaml",
  html: "html", xml: "html", htm: "html", svg: "html", vue: "html",
  css: "css", scss: "css", diff: "diff", patch: "diff", sql: "sql", sqlite: "sql", postgres: "sql",
  go: "go", golang: "go", c: "c", h: "c", cpp: "c", "c++": "c", cc: "c", hpp: "c", cs: "java", csharp: "java",
  java: "java", kotlin: "java", kt: "java", swift: "java",
};

const sets = new Map<string, Set<string>>();
function wordSet(words: string | undefined, nocase = false): Set<string> {
  const key = (nocase ? "i:" : ":") + (words ?? "");
  let set = sets.get(key);
  if (!set) {
    set = new Set((words ?? "").split(" ").filter(Boolean).map((w) => (nocase ? w.toLowerCase() : w)));
    sets.set(key, set);
  }
  return set;
}

export const escapeHtml = (text: string) =>
  text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

/** Whether the language is known (otherwise the code is left plain). */
export function known(lang: string): boolean {
  return lang.toLowerCase() in ALIASES;
}

type Piece = [cls: string, text: string];

const NUMBER = /^(?:0[xX][\da-fA-F_]+|0[bB][01_]+|\d[\d_]*(?:\.\d+)?(?:[eE][+-]?\d+)?[a-zA-Z]{0,3})/;
const WORD = /^[A-Za-z_][\w-]*/;
const WORD_NO_DASH = /^[A-Za-z_$][\w$]*/;

function scan(code: string, lang: Lang): Piece[] {
  const out: Piece[] = [];
  const keywords = wordSet(lang.keywords, lang.nocase);
  const literals = wordSet(lang.literals, lang.nocase);
  const isWord = lang.nocase ? (w: string) => w.toLowerCase() : (w: string) => w;
  let plain = "";
  const flush = () => {
    if (plain) out.push(["", plain]);
    plain = "";
  };
  const push = (cls: string, text: string) => {
    flush();
    out.push([cls, text]);
  };
  let i = 0;
  while (i < code.length) {
    const rest = code.slice(i, i + 4096);
    const c = code[i];
    const atLineStart = i === 0 || code[i - 1] === "\n";
    if (atLineStart && lang.key) {
      const m = lang.key.exec(code.slice(i, code.indexOf("\n", i) < 0 ? undefined : code.indexOf("\n", i)));
      if (m) {
        const at = m[0].length - m[1].length;
        if (at > 0) plain += m[0].slice(0, at);
        push("p", m[1]);
        i += m[0].length;
        continue;
      }
    }
    const lineStart = lang.line?.find((l) => code.startsWith(l, i));
    if (lineStart !== undefined) {
      const end = code.indexOf("\n", i);
      const stop = end < 0 ? code.length : end;
      push("c", code.slice(i, stop));
      i = stop;
      continue;
    }
    const block = lang.block?.find(([open]) => code.startsWith(open, i));
    if (block) {
      const end = code.indexOf(block[1], i + block[0].length);
      const stop = end < 0 ? code.length : end + block[1].length;
      push("c", code.slice(i, stop));
      i = stop;
      continue;
    }
    if (lang.quotes?.includes(c)) {
      let j = i + 1;
      while (j < code.length && code[j] !== c) {
        // A string stops at the end of the line unless it is a template.
        if (code[j] === "\n" && c !== "`") break;
        j += code[j] === "\\" ? 2 : 1;
      }
      const stop = Math.min(code.length, code[j] === c ? j + 1 : j);
      const text = code.slice(i, stop);
      let cls = "s";
      if (lang.jsonKeys && /^[ \t]*:/.test(code.slice(stop, stop + 64))) cls = "p";
      push(cls, text);
      i = stop;
      continue;
    }
    if (lang.dollar && c === "$") {
      const m = /^\$(?:\{[^}\n]*\}|\([\w ]*|[A-Za-z_]\w*|[?#@*!$0-9])/.exec(rest);
      if (m) {
        push("v", m[0]);
        i += m[0].length;
        continue;
      }
    }
    if (/\d/.test(c) && !/\w/.test(code[i - 1] ?? " ")) {
      const m = NUMBER.exec(rest);
      if (m) {
        push("n", m[0]);
        i += m[0].length;
        continue;
      }
    }
    const word = (lang.key || lang.dollar || lang.jsonKeys ? WORD : WORD_NO_DASH).exec(rest);
    if (word && (i === 0 || !/[\w$]/.test(code[i - 1]))) {
      const w = word[0];
      const key = isWord(w);
      if (keywords.has(key)) push("k", w);
      else if (literals.has(key)) push("n", w);
      else if (lang.capitals && /^[A-Z]/.test(w)) push("t", w);
      else plain += w;
      i += w.length;
      continue;
    }
    plain += c;
    i += 1;
  }
  flush();
  return out;
}

/** Tags and their attributes, entities, comments. */
function scanHtml(code: string): Piece[] {
  const out: Piece[] = [];
  const re = /<!--[\s\S]*?(?:-->|$)|<\/?[A-Za-z][^\s>/]*(?:"[^"]*"|'[^']*'|[^>"'])*>?|&[#\w]+;/g;
  let last = 0;
  for (const m of code.matchAll(re)) {
    if (m.index > last) out.push(["", code.slice(last, m.index)]);
    const text = m[0];
    if (text.startsWith("<!--")) out.push(["c", text]);
    else if (text.startsWith("&")) out.push(["n", text]);
    else {
      const head = /^<\/?[^\s>/]+/.exec(text)![0];
      out.push(["k", head]);
      const attr = /([\w:@.-]+)(=)?("[^"]*"|'[^']*')?|[^\w\s]+|\s+/g;
      for (const a of text.slice(head.length).matchAll(attr)) {
        if (a[1]) {
          out.push(["a", a[1]]);
          if (a[2]) out.push(["", a[2]]);
          if (a[3]) out.push(["s", a[3]]);
        } else out.push(["", a[0]]);
      }
    }
    last = m.index + text.length;
  }
  if (last < code.length) out.push(["", code.slice(last)]);
  return out;
}

function scanDiff(code: string): Piece[] {
  return code.split("\n").flatMap((line, n): Piece[] => {
    const nl: Piece[] = n > 0 ? [["", "\n"]] : [];
    let cls = "";
    if (/^(\+\+\+|---|diff |index )/.test(line)) cls = "k";
    else if (line.startsWith("@@")) cls = "t";
    else if (line.startsWith("+")) cls = "add";
    else if (line.startsWith("-")) cls = "del";
    return [...nl, [cls, line]];
  });
}

/**
 * The code as one `<span class="l">` per line, separated by newlines, so that
 * the text of the block is the code itself. `lang` is whatever was written
 * after the fence. Each line is balanced on its own.
 */
export function highlight(code: string, lang: string): string {
  const name = ALIASES[lang.toLowerCase()];
  let pieces: Piece[];
  if (!name) pieces = [["", code]];
  else if (name === "html") pieces = scanHtml(code);
  else if (name === "diff") pieces = scanDiff(code);
  else pieces = scan(code, LANGS[name]);
  const lines: string[] = [""];
  for (const [cls, text] of pieces) {
    text.split("\n").forEach((part, n) => {
      if (n > 0) lines.push("");
      if (!part) return;
      lines[lines.length - 1] += cls ? `<span class="tk-${cls}">${escapeHtml(part)}</span>` : escapeHtml(part);
    });
  }
  return lines.map((l) => `<span class="l">${l}</span>`).join("\n");
}
