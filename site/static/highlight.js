// CodeSculpt-Pipe syntax colouring for the playground editor. Same token classes (t-*) and rules as
// the build-time highlighter in site/build.py and the README banner.
const RE = /(#.*$)|("(?:[^"\\]|\\.)*"?|'(?:[^'\\]|\\.)*'?)|(\b\d+(?:\.\d+)?(?:e[-+]?\d+)?\b)|([A-Za-z_]\w*)(?=\s*\()|([A-Za-z_]\w*)|(\||=(?!=))|([(),\[\]:])/g;
const KW = new Set(["if", "else", "for", "in", "and", "or", "not", "def", "return", "true", "false", "True", "False", "assert"]);

export function esc(s) {
  return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

export function highlightLine(line) {
  let out = "", last = 0, m;
  RE.lastIndex = 0;
  while ((m = RE.exec(line))) {
    if (m[0] === "") { RE.lastIndex++; continue; }
    out += esc(line.slice(last, m.index));
    const cls = m[1] ? "com" : m[2] ? "str" : m[3] ? "num" : m[4] ? "fn" : m[5] ? (KW.has(m[5]) ? "kw" : "name") : m[6] ? "op" : "p";
    out += `<span class="t-${cls}">${esc(m[0])}</span>`;
    last = RE.lastIndex;
  }
  return out + esc(line.slice(last));
}

/** Highlight a whole script; each line in its own span so a line can be marked (errors). */
export function highlight(code, errLine = 0) {
  return code.split("\n").map((l, i) => `<span class="hl-line${i + 1 === errLine ? " err" : ""}">${highlightLine(l)}</span>`).join("\n");
}
