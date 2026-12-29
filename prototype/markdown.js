// CodeNexus High-Concurrency XSS-Safe Markdown & LaTeX Math Renderer
// Features:
// - Bounded O(1) Map LRU cache (max 256 entries / 2MB source budget) to avoid
//   re-parsing statements/discussions across polling ticks, countdowns, and tab switches.
// - Strict HTML escaping before formatting; zero eval, zero external CDN, Chrome 109+ safe.

// Load the same local DOMPurify ESM module in both raw/dev and Vite-bundled builds.
// In Node unit tests (no DOM), DOMPurify.isSupported is false so the strict HTML-escaping
// renderer runs directly without a DOM shim; in all browsers DOMPurify always sanitizes.
import DOMPurify from "./vendor/purify.es.mjs";
const purifier = DOMPurify?.isSupported ? DOMPurify : null;
const markdownPolicy = {
  ALLOWED_TAGS: [
    "a", "blockquote", "br", "code", "del", "div", "em", "h1", "h2", "h3", "h4", "h5", "h6",
    "hr", "li", "ol", "p", "pre", "span", "strong", "sub", "sup", "table", "tbody", "td",
    "th", "thead", "tr", "ul",
  ],
  ALLOWED_ATTR: ["class", "data-lang", "href", "target", "rel"],
  ALLOW_DATA_ATTR: false,
};

const MAX_CACHE_ENTRIES = 256;
const MAX_CACHE_CHARS = 2_000_000;

const renderCache = new Map();
let cachedChars = 0;
let cacheHits = 0;
let cacheMisses = 0;

function fnv1aHash(str) {
  let h = 2166136261 >>> 0;
  for (let i = 0; i < str.length; i += 1) {
    h ^= str.charCodeAt(i);
    h = Math.imul(h, 16777619) >>> 0;
  }
  return h.toString(36);
}

function escapeHtml(raw) {
  return String(raw ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

const MAX_MATH_DEPTH = 24;
const MAX_MATH_LEN = 8192;

function safeLinkUrl(raw) {
  const s = String(raw || "").trim();
  if (!s || /[\x00-\x1f\x7f]/.test(s)) return null;
  if (s.startsWith("#")) return s;
  if (s.startsWith("/") && !s.startsWith("//")) return s;
  if (/^https?:\/\//i.test(s)) return s;
  return null;
}

const MATH_SYMBOLS = {
  le: "≤", leq: "≤", ge: "≥", geq: "≥", ne: "≠", neq: "≠",
  times: "×", cdot: "·", div: "÷", pm: "±", mp: "∓",
  dots: "…", ldots: "…", cdots: "⋯", vdots: "⋮", ddots: "⋱",
  infty: "∞", sum: "∑", prod: "∏", int: "∫", partial: "∂", nabla: "∇",
  to: "→", rightarrow: "→", leftarrow: "←", leftrightarrow: "↔",
  Rightarrow: "⇒", Leftarrow: "⇐", Leftrightarrow: "⇔", iff: "⇔", mapsto: "↦",
  in: "∈", notin: "∉", ni: "∋", subset: "⊂", subseteq: "⊆", supset: "⊃", supseteq: "⊇",
  cup: "∪", cap: "∩", emptyset: "∅", varnothing: "∅",
  forall: "∀", exists: "∃", neg: "¬", lnot: "¬", land: "∧", lor: "∨", oplus: "⊕",
  approx: "≈", equiv: "≡", sim: "∼", simeq: "≃", cong: "≅", propto: "∝",
  lfloor: "⌊", rfloor: "⌋", lceil: "⌈", rceil: "⌉", langle: "⟨", rangle: "⟩",
  mid: "|", parallel: "∥", perp: "⊥", angle: "∠",
  alpha: "α", beta: "β", gamma: "γ", delta: "δ", epsilon: "ε", varepsilon: "ε",
  zeta: "ζ", eta: "η", theta: "θ", vartheta: "ϑ", iota: "ι", kappa: "κ",
  lambda: "λ", mu: "μ", nu: "ν", xi: "ξ", pi: "π", rho: "ρ", sigma: "σ",
  tau: "τ", upsilon: "υ", phi: "φ", varphi: "φ", chi: "χ", psi: "ψ", omega: "ω",
  Gamma: "Γ", Delta: "Δ", Theta: "Θ", Lambda: "Λ", Xi: "Ξ", Pi: "Π",
  Sigma: "Σ", Upsilon: "Υ", Phi: "Φ", Psi: "Ψ", Omega: "Ω",
  mathbb: "", mathrm: "", mathbf: "", mathit: "", text: "",
  left: "", right: "", big: "", Big: "", bigg: "", Bigg: "",
  quad: "\u2003", qquad: "\u2003\u2003", ",": "\u2009", ";": "\u2005", "!": "",
  bmod: " mod ", mod: " mod ", gcd: "gcd", lcm: "lcm", log: "log", ln: "ln",
  sin: "sin", cos: "cos", tan: "tan", min: "min", max: "max", lim: "lim",
  arg: "arg", exp: "exp", det: "det", deg: "deg",
};

const BLACKBOARD_MAP = { N: "ℕ", Z: "ℤ", Q: "ℚ", R: "ℝ", C: "ℂ" };

function readBraceGroup(src, startIdx) {
  if (src[startIdx] !== "{") return null;
  let depth = 0;
  for (let i = startIdx; i < src.length; i += 1) {
    if (src[i] === "\\" && i + 1 < src.length) {
      i += 1;
      continue;
    }
    if (src[i] === "{") depth += 1;
    else if (src[i] === "}") {
      depth -= 1;
      if (depth === 0) {
        return { content: src.slice(startIdx + 1, i), next: i + 1 };
      }
    }
  }
  return { content: src.slice(startIdx + 1), next: src.length };
}

function readScriptAtom(src, idx, depth = 0) {
  while (idx < src.length && src[idx] === " ") idx += 1;
  if (idx >= src.length) return { html: "", next: idx };
  if (src[idx] === "{") {
    const grp = readBraceGroup(src, idx);
    return { html: renderMathInner(grp.content, depth + 1), next: grp.next };
  }
  if (src[idx] === "\\") {
    let end = idx + 1;
    while (end < src.length && /[a-zA-Z]/.test(src[end])) end += 1;
    if (end === idx + 1 && end < src.length) end += 1;
    const cmd = src.slice(idx + 1, end);
    const sym = MATH_SYMBOLS[cmd];
    return { html: sym !== undefined ? escapeHtml(sym) : escapeHtml(src.slice(idx, end)), next: end };
  }
  return { html: escapeHtml(src[idx]), next: idx + 1 };
}

function renderMathInner(tex, depth = 0) {
  const s = String(tex ?? "");
  if (depth >= MAX_MATH_DEPTH || s.length > MAX_MATH_LEN) {
    return escapeHtml(s);
  }
  let out = "";
  let i = 0;
  while (i < s.length) {
    const ch = s[i];
    if (ch === "\\") {
      const nextCh = s[i + 1];
      if (nextCh === "\\" ) {
        out += "<br>";
        i += 2;
        continue;
      }
      if (nextCh === " " || nextCh === "," || nextCh === ";" || nextCh === "!") {
        out += MATH_SYMBOLS[nextCh] ?? " ";
        i += 2;
        continue;
      }
      if (nextCh && "{}%$&_#".includes(nextCh)) {
        out += escapeHtml(nextCh);
        i += 2;
        continue;
      }
      let end = i + 1;
      while (end < s.length && /[a-zA-Z]/.test(s[end])) end += 1;
      const cmd = s.slice(i + 1, end);
      if (cmd === "frac" || cmd === "dfrac" || cmd === "tfrac") {
        let pos = end;
        while (pos < s.length && s[pos] === " ") pos += 1;
        const num = readBraceGroup(s, pos);
        if (num) {
          let pos2 = num.next;
          while (pos2 < s.length && s[pos2] === " ") pos2 += 1;
          const den = readBraceGroup(s, pos2);
          if (den) {
            out += `<span class="cn-frac"><span class="cn-frac__num">${renderMathInner(num.content, depth + 1)}</span><span class="cn-frac__den">${renderMathInner(den.content, depth + 1)}</span></span>`;
            i = den.next;
            continue;
          }
        }
      }
      if (cmd === "sqrt") {
        let pos = end;
        let rootHtml = "";
        while (pos < s.length && s[pos] === " ") pos += 1;
        if (s[pos] === "[") {
          const close = s.indexOf("]", pos + 1);
          if (close !== -1) {
            rootHtml = `<sup class="cn-sqrt-idx">${renderMathInner(s.slice(pos + 1, close), depth + 1)}</sup>`;
            pos = close + 1;
          }
        }
        while (pos < s.length && s[pos] === " ") pos += 1;
        const body = readBraceGroup(s, pos);
        if (body) {
          out += `${rootHtml}<span class="cn-sqrt">√<span class="cn-sqrt__body">${renderMathInner(body.content, depth + 1)}</span></span>`;
          i = body.next;
          continue;
        }
      }
      if (cmd === "text" || cmd === "mathrm" || cmd === "operatorname") {
        let pos = end;
        while (pos < s.length && s[pos] === " ") pos += 1;
        const grp = readBraceGroup(s, pos);
        if (grp) {
          out += `<span class="cn-math-rm">${escapeHtml(grp.content)}</span>`;
          i = grp.next;
          continue;
        }
      }
      if (cmd === "mathbf" || cmd === "boldsymbol") {
        let pos = end;
        while (pos < s.length && s[pos] === " ") pos += 1;
        const grp = readBraceGroup(s, pos);
        if (grp) {
          out += `<strong class="cn-math-rm">${renderMathInner(grp.content, depth + 1)}</strong>`;
          i = grp.next;
          continue;
        }
      }
      if (cmd === "mathbb") {
        let pos = end;
        while (pos < s.length && s[pos] === " ") pos += 1;
        const grp = readBraceGroup(s, pos);
        if (grp) {
          const mapped = grp.content
            .split("")
            .map((c) => BLACKBOARD_MAP[c] || c)
            .join("");
          out += `<span class="cn-math-rm">${escapeHtml(mapped)}</span>`;
          i = grp.next;
          continue;
        }
      }
      if (cmd === "pmod") {
        let pos = end;
        while (pos < s.length && s[pos] === " ") pos += 1;
        const grp = readBraceGroup(s, pos);
        if (grp) {
          out += ` <span class="cn-math-rm">(mod ${renderMathInner(grp.content, depth + 1)})</span>`;
          i = grp.next;
          continue;
        }
      }
      if (Object.prototype.hasOwnProperty.call(MATH_SYMBOLS, cmd)) {
        const sym = MATH_SYMBOLS[cmd];
        if (sym) {
          const isFn = /^[a-z]+$/.test(sym);
          out += isFn ? `<span class="cn-math-rm">${escapeHtml(sym)}</span>` : escapeHtml(sym);
        }
        i = end;
        continue;
      }
      out += escapeHtml(cmd ? cmd : "\\");
      i = end > i + 1 ? end : i + 1;
      continue;
    }
    if (ch === "^" || ch === "_") {
      const atom = readScriptAtom(s, i + 1, depth);
      out += ch === "^" ? `<sup>${atom.html}</sup>` : `<sub>${atom.html}</sub>`;
      i = atom.next;
      continue;
    }
    if (ch === "{") {
      const grp = readBraceGroup(s, i);
      out += renderMathInner(grp.content, depth + 1);
      i = grp.next;
      continue;
    }
    if (ch === "}") {
      i += 1;
      continue;
    }
    if (ch === "-") {
      out += "−";
      i += 1;
      continue;
    }
    out += escapeHtml(ch);
    i += 1;
  }
  return out;
}

function replaceInlineMath(str, replacer) {
  let out = "";
  let i = 0;
  const n = str.length;
  while (i < n) {
    if (str[i] === "$" && str[i - 1] !== "$" && str[i + 1] !== "$" && i + 1 < n && !/\s/.test(str[i + 1])) {
      let j = i + 1;
      let found = -1;
      while (j < n && str[j] !== "\n") {
        if (str[j] === "$") {
          if (str[j + 1] !== "$" && j > i + 1 && !/\s/.test(str[j - 1])) {
            found = j;
          }
          break;
        }
        j += 1;
      }
      if (found !== -1) {
        out += replacer(str.slice(i + 1, found).trim());
        i = found + 1;
        continue;
      }
    }
    out += str[i];
    i += 1;
  }
  return out;
}

function replaceMarkdownLinks(str, replacer) {
  let out = "";
  let i = 0;
  const n = str.length;
  while (i < n) {
    if (str[i] === "[") {
      const closeBracket = str.indexOf("]", i + 1);
      if (closeBracket > i + 1 && closeBracket + 1 < n && str[closeBracket + 1] === "(") {
        let j = closeBracket + 2;
        let depth = 1;
        let hasSpace = false;
        while (j < n && depth > 0) {
          const ch = str[j];
          if (ch === "\n" || ch === " " || ch === "\t") {
            hasSpace = true;
            break;
          }
          if (ch === "(") depth += 1;
          else if (ch === ")") depth -= 1;
          j += 1;
        }
        if (!hasSpace && depth === 0 && j > closeBracket + 3) {
          const label = str.slice(i + 1, closeBracket);
          const url = str.slice(closeBracket + 2, j - 1);
          out += replacer(label, url);
          i = j;
          continue;
        }
      }
    }
    out += str[i];
    i += 1;
  }
  return out;
}

function renderInline(raw) {
  const placeholders = [];
  const stash = (html) => {
    const token = `\u0000P${placeholders.length}\u0000`;
    placeholders.push(html);
    return token;
  };

  let s = String(raw ?? "");
  // 1) Protect escaped dollars
  s = s.replace(/\\\$/g, () => stash("$"));

  // 2) Inline code `...`
  s = s.replace(/`([^`\n]+)`/g, (_, code) =>
    stash(`<code class="md-code">${escapeHtml(code)}</code>`),
  );

  // 3) Display math $$...$$ inline fallback
  s = s.replace(/\$\$([^$\n]+?)\$\$/g, (_, tex) =>
    stash(`<span class="cn-math cn-math--display">${renderMathInner(tex.trim())}</span>`),
  );

  // 4) Inline math \(...\)
  s = s.replace(/\\\((.+?)\\\)/g, (_, tex) =>
    stash(`<span class="cn-math">${renderMathInner(tex.trim())}</span>`),
  );

  // 5) Inline math $...$ (linear-time, lookbehind-free for Safari 15.4+ compatibility)
  s = replaceInlineMath(s, (tex) =>
    stash(`<span class="cn-math">${renderMathInner(tex)}</span>`),
  );

  // 6) Escape remaining raw text strictly before Markdown inline syntax
  s = escapeHtml(s);

  // 7) Safe links [text](url) — linear-time O(n) scanner (no ReDoS)
  s = replaceMarkdownLinks(s, (label, url) => {
    const safe = safeLinkUrl(url);
    if (!safe) return label;
    const ext = /^https?:\/\//i.test(safe) ? ' target="_blank" rel="noopener noreferrer"' : "";
    return stash(`<a class="md-link" href="${escapeHtml(safe)}"${ext}>${label}</a>`);
  });

  // 8) Bold, italic, strikethrough
  s = s.replace(/\*\*([^*]+?)\*\*/g, "<strong>$1</strong>");
  s = s.replace(/~~([^~]+?)~~/g, "<del>$1</del>");
  s = s.replace(/(^|[^*\w])\*([^*\n]+?)\*(?!\*)/g, "$1<em>$2</em>");

  // 9) Restore stashed HTML
  return s.replace(/\u0000P(\d+)\u0000/g, (_, idx) => placeholders[Number(idx)] ?? "");
}

function isTableSeparator(line) {
  const t = line.trim();
  if (!t.includes("|") || !t.includes("-")) return false;
  const cells = t.replace(/^\|/, "").replace(/\|$/, "").split("|");
  return cells.length >= 1 && cells.every((c) => /^:?-{3,}:?$/.test(c.trim()));
}

function splitTableRow(line) {
  return line
    .trim()
    .replace(/^\|/, "")
    .replace(/\|$/, "")
    .split("|")
    .map((c) => c.trim());
}

function renderMarkdownUncached(source) {
  const normalized = String(source ?? "").replace(/\r\n?/g, "\n").trim();
  if (!normalized) return "";
  const lines = normalized.split("\n");
  const blocks = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (!trimmed) {
      i += 1;
      continue;
    }

    // Fenced code block ```
    const fenceMatch = trimmed.match(/^```([a-zA-Z0-9_+-]*)\s*$/);
    if (fenceMatch) {
      const lang = fenceMatch[1] || "";
      const codeLines = [];
      i += 1;
      while (i < lines.length && !lines[i].trim().startsWith("```")) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      blocks.push(
        `<pre class="md-pre"${lang ? ` data-lang="${escapeHtml(lang)}"` : ""}><code>${escapeHtml(codeLines.join("\n"))}</code></pre>`,
      );
      continue;
    }

    // Display math block $$ ... $$ or \[ ... \]
    if (trimmed === "$$" || trimmed === "\\[") {
      const endTok = trimmed === "$$" ? "$$" : "\\]";
      const mathLines = [];
      i += 1;
      while (i < lines.length && lines[i].trim() !== endTok) {
        mathLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      blocks.push(`<div class="cn-math-block">${renderMathInner(mathLines.join("\n").trim())}</div>`);
      continue;
    }
    const singleDisplay = trimmed.match(/^\$\$(.+)\$\$$/) || trimmed.match(/^\\\[(.+)\\\]$/);
    if (singleDisplay) {
      blocks.push(`<div class="cn-math-block">${renderMathInner(singleDisplay[1].trim())}</div>`);
      i += 1;
      continue;
    }

    // Horizontal rule
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      blocks.push('<hr class="md-hr">');
      i += 1;
      continue;
    }

    // Heading #..####
    const headingMatch = trimmed.match(/^(#{1,4})\s+(.+?)\s*#*$/);
    if (headingMatch) {
      const lvl = Math.min(6, headingMatch[1].length + 2);
      blocks.push(`<h${lvl} class="md-h md-h--${headingMatch[1].length}">${renderInline(headingMatch[2])}</h${lvl}>`);
      i += 1;
      continue;
    }

    // Blockquote
    if (trimmed.startsWith(">")) {
      const qLines = [];
      while (i < lines.length && lines[i].trim().startsWith(">")) {
        qLines.push(lines[i].trim().replace(/^>\s?/, ""));
        i += 1;
      }
      blocks.push(`<blockquote class="md-quote">${renderInline(qLines.join(" "))}</blockquote>`);
      continue;
    }

    // Table
    if (trimmed.includes("|") && i + 1 < lines.length && isTableSeparator(lines[i + 1])) {
      const headers = splitTableRow(line);
      i += 2;
      const rows = [];
      while (i < lines.length && lines[i].trim() && lines[i].includes("|")) {
        rows.push(splitTableRow(lines[i]));
        i += 1;
      }
      blocks.push(`
        <div class="table-wrap md-table-wrap">
          <table class="data-table">
            <thead><tr>${headers.map((h) => `<th>${renderInline(h)}</th>`).join("")}</tr></thead>
            <tbody>${rows
              .map(
                (r) =>
                  `<tr>${headers.map((_, ci) => `<td>${renderInline(r[ci] ?? "")}</td>`).join("")}</tr>`,
              )
              .join("")}</tbody>
          </table>
        </div>
      `);
      continue;
    }

    // Unordered list
    if (/^[-*+]\s+/.test(trimmed)) {
      const items = [];
      while (i < lines.length && /^[-*+]\s+/.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(/^[-*+]\s+/, ""));
        i += 1;
      }
      blocks.push(`<ul class="md-list">${items.map((it) => `<li>${renderInline(it)}</li>`).join("")}</ul>`);
      continue;
    }

    // Ordered list
    if (/^\d+\.\s+/.test(trimmed)) {
      const items = [];
      while (i < lines.length && /^\d+\.\s+/.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(/^\d+\.\s+/, ""));
        i += 1;
      }
      blocks.push(`<ol class="md-list">${items.map((it) => `<li>${renderInline(it)}</li>`).join("")}</ol>`);
      continue;
    }

    // Paragraph (coalesce consecutive non-special lines)
    const paraLines = [];
    while (i < lines.length) {
      const cur = lines[i].trim();
      if (
        !cur ||
        cur.startsWith("```") ||
        cur === "$$" ||
        cur === "\\[" ||
        /^#{1,4}\s+/.test(cur) ||
        cur.startsWith(">") ||
        /^[-*+]\s+/.test(cur) ||
        /^\d+\.\s+/.test(cur) ||
        /^(-{3,}|\*{3,}|_{3,})$/.test(cur) ||
        (cur.includes("|") && i + 1 < lines.length && isTableSeparator(lines[i + 1]))
      ) {
        break;
      }
      paraLines.push(cur);
      i += 1;
    }
    blocks.push(`<p>${paraLines.map((l) => renderInline(l)).join("<br>")}</p>`);
  }

  return blocks.join("");
}

/**
 * Render Markdown + LaTeX math with a bounded O(1) LRU cache.
 * Safe for repeated calls during 1s contest timers and judge polling.
 */
export function renderMarkdownCached(source) {
  const text = Array.isArray(source) ? source.join("\n\n") : String(source ?? "");
  if (!text) return "";
  const key = `${text.length}:${fnv1aHash(text)}`;
  const cached = renderCache.get(key);
  if (cached && cached.source === text) {
    cacheHits += 1;
    // Promote to most-recently-used in O(1)
    renderCache.delete(key);
    renderCache.set(key, cached);
    return cached.html;
  }
  cacheMisses += 1;
  const rendered = renderMarkdownUncached(text);
  const html = purifier ? purifier.sanitize(rendered, markdownPolicy) : rendered;
  const weight = text.length + html.length;
  while (
    renderCache.size >= MAX_CACHE_ENTRIES ||
    (cachedChars + weight > MAX_CACHE_CHARS && renderCache.size > 0)
  ) {
    const oldestKey = renderCache.keys().next().value;
    const oldestVal = renderCache.get(oldestKey);
    renderCache.delete(oldestKey);
    if (oldestVal) cachedChars -= oldestVal.weight;
  }
  renderCache.set(key, { source: text, html, weight });
  cachedChars += weight;
  return html;
}

export function getMarkdownCacheStats() {
  return {
    entries: renderCache.size,
    cachedChars,
    hits: cacheHits,
    misses: cacheMisses,
  };
}

export function clearMarkdownCache() {
  renderCache.clear();
  cachedChars = 0;
  cacheHits = 0;
  cacheMisses = 0;
}
