export interface DiffLine {
  sign: " " | "-" | "+";
  text: string;
}

/** Above this many cell comparisons, everything is removed then added. */
const LIMIT = 1_000_000;

const lines = (text: string) => (text === "" ? [] : text.split("\n"));
const marked = (sign: DiffLine["sign"], texts: string[]) => texts.map((text) => ({ sign, text }));

/** Line by line, nothing left out. */
export function diffLines(before: string, after: string): DiffLine[] {
  const a = lines(before);
  const b = lines(after);
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let tail = 0;
  while (tail < a.length - start && tail < b.length - start && a.at(-1 - tail) === b.at(-1 - tail)) {
    tail++;
  }
  return [
    ...marked(" ", a.slice(0, start)),
    ...middle(a.slice(start, a.length - tail), b.slice(start, b.length - tail)),
    ...marked(" ", a.slice(a.length - tail)),
  ];
}

/** Longest common subsequence. */
function middle(a: string[], b: string[]): DiffLine[] {
  if (a.length * b.length > LIMIT) return [...marked("-", a), ...marked("+", b)];
  const width = b.length + 1;
  const common = new Uint32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      common[i * width + j] =
        a[i] === b[j]
          ? common[(i + 1) * width + j + 1] + 1
          : Math.max(common[(i + 1) * width + j], common[i * width + j + 1]);
    }
  }
  const out: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) {
      out.push({ sign: " ", text: a[i] });
      i++;
      j++;
    } else if (common[(i + 1) * width + j] >= common[i * width + j + 1]) {
      out.push({ sign: "-", text: a[i++] });
    } else {
      out.push({ sign: "+", text: b[j++] });
    }
  }
  return [...out, ...marked("-", a.slice(i)), ...marked("+", b.slice(j))];
}
