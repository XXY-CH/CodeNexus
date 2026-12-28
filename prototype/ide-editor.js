// CodeNexus V2 Zero-Dependency Engineering Code Editor (Python 3 & C++20)
import { tr } from "./i18n.js";

const PYTHON_KEYWORDS = new Set([
  "False", "None", "True", "and", "as", "assert", "async", "await",
  "break", "case", "class", "continue", "def", "del", "elif", "else",
  "except", "finally", "for", "from", "global", "if", "import", "in",
  "is", "lambda", "match", "nonlocal", "not", "or", "pass", "raise",
  "return", "try", "while", "with", "yield",
]);

const PYTHON_BUILTINS = new Set([
  "abs", "all", "any", "ascii", "bin", "bisect", "bool", "bytearray",
  "bytes", "callable", "chr", "classmethod", "collections", "complex",
  "Counter", "defaultdict", "deque", "dict", "dir", "divmod",
  "enumerate", "eval", "exec", "filter", "float", "format", "frozenset",
  "functools", "gcd", "getattr", "hasattr", "hash", "heapq", "hex",
  "id", "inf", "input", "int", "isinstance", "issubclass", "iter",
  "itertools", "lcm", "len", "list", "lru_cache", "map", "math", "max",
  "memoryview", "min", "next", "object", "oct", "open", "ord", "pow",
  "print", "property", "range", "repr", "reversed", "round", "set",
  "setattr", "slice", "sorted", "sqrt", "staticmethod", "stderr",
  "stdin", "stdout", "str", "sum", "super", "sys", "tuple", "type",
  "vars", "zip",
]);

const CPP_KEYWORDS = new Set([
  "alignas", "alignof", "and", "and_eq", "asm", "auto", "bitand",
  "bitor", "break", "case", "catch", "class", "co_await", "co_return",
  "co_yield", "compl", "concept", "const", "const_cast", "consteval",
  "constexpr", "constinit", "continue", "decltype", "default", "delete",
  "do", "dynamic_cast", "else", "enum", "explicit", "export", "extern",
  "false", "final", "for", "friend", "goto", "if", "inline", "mutable",
  "namespace", "new", "noexcept", "not", "not_eq", "nullptr", "NULL",
  "operator", "or", "or_eq", "override", "private", "protected",
  "public", "register", "reinterpret_cast", "requires", "return",
  "sizeof", "static", "static_assert", "static_cast", "struct",
  "switch", "template", "this", "thread_local", "throw", "true", "try",
  "typedef", "typeid", "typename", "union", "using", "virtual",
  "volatile", "while", "xor", "xor_eq",
]);

const CPP_BUILTINS = new Set([
  "abs", "accumulate", "array", "binary_search", "bitset", "bool",
  "cerr", "char", "char16_t", "char32_t", "char8_t", "cin", "clog",
  "cout", "deque", "double", "endl", "fabs", "fill", "float", "forward",
  "function", "gcd", "greater", "ifstream", "int", "int16_t", "int32_t",
  "int64_t", "int8_t", "INT_MAX", "INT_MIN", "ios", "ios_base", "iota",
  "istream", "lcm", "less", "list", "ll", "LLONG_MAX", "LLONG_MIN",
  "long", "lower_bound", "make_pair", "make_tuple", "map", "max",
  "max_element", "memcpy", "memset", "min", "min_element", "move",
  "multimap", "multiset", "next_permutation", "numeric_limits",
  "ofstream", "optional", "ostream", "pair", "printf", "priority_queue",
  "ptrdiff_t", "puts", "queue", "reverse", "scanf", "set", "short",
  "signed", "size_t", "sort", "span", "stable_sort", "stack", "std",
  "stoi", "stoll", "string", "string_view", "stringstream", "swap",
  "to_string", "tuple", "uint16_t", "uint32_t", "uint64_t", "uint8_t",
  "ull", "unordered_map", "unordered_set", "unsigned", "upper_bound",
  "variant", "vector", "void", "wchar_t",
]);

const CPP_DIRECTIVES = new Set([
  "include", "define", "ifdef", "ifndef", "if", "elif", "else",
  "endif", "pragma", "undef", "error", "line", "warning",
]);

const PY_OPERATORS = [
  "**=", "//=", ">>=", "<<=",
  "**", "//", "==", "!=", "<=", ">=", ":=", "->",
  "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<", ">>",
  "+", "-", "*", "/", "%", "=", "<", ">", "&", "|", "^", "~", ":", "@",
];

const CPP_OPERATORS = [
  "<=>", "<<=", ">>=", "->*",
  "::", "->", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||",
  "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=",
  "+", "-", "*", "/", "%", "=", "<", ">", "!", "&", "|", "^", "~", "?", ":",
];

const MOUNTED_INSTANCES = new WeakMap();

const JAVA_KEYWORDS = new Set([
  "abstract", "assert", "boolean", "break", "byte", "case", "catch", "char", "class",
  "continue", "default", "do", "double", "else", "enum", "extends", "final", "finally",
  "float", "for", "if", "implements", "import", "instanceof", "int", "interface", "long",
  "new", "null", "package", "private", "protected", "public", "return", "short", "static",
  "super", "switch", "synchronized", "this", "throw", "throws", "true", "false", "try",
  "var", "void", "while",
]);

const JAVA_TYPES = new Set([
  "String", "System", "Scanner", "BufferedReader", "InputStreamReader", "PrintWriter",
  "StringBuilder", "StringTokenizer", "Arrays", "Collections", "Math", "Integer", "Long",
  "Double", "Character", "List", "ArrayList", "LinkedList", "Map", "HashMap", "TreeMap",
  "Set", "HashSet", "TreeSet", "Queue", "ArrayDeque", "PriorityQueue", "Object", "Exception",
]);

const RUST_KEYWORDS = new Set([
  "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
  "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
  "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
  "trait", "true", "type", "unsafe", "use", "where", "while",
]);

const RUST_TYPES = new Set([
  "bool", "char", "str", "i8", "i16", "i32", "i64", "i128", "isize",
  "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64",
  "String", "Vec", "Option", "Result", "Some", "None", "Ok", "Err",
  "HashMap", "HashSet", "BTreeMap", "BTreeSet", "VecDeque", "BinaryHeap", "Box", "Rc", "Arc",
  "println", "print", "eprintln", "format", "vec", "stdin", "stdout", "io", "BufRead", "Write",
]);

const GO_KEYWORDS = new Set([
  "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough",
  "for", "func", "go", "goto", "if", "import", "interface", "map", "package", "range",
  "return", "select", "struct", "switch", "type", "var", "true", "false", "nil", "iota",
]);

const GO_TYPES = new Set([
  "bool", "byte", "complex64", "complex128", "error", "float32", "float64",
  "int", "int8", "int16", "int32", "int64", "rune", "string",
  "uint", "uint8", "uint16", "uint32", "uint64", "uintptr",
  "append", "cap", "close", "copy", "delete", "len", "make", "max", "min", "new", "panic",
  "fmt", "bufio", "os", "sort", "math", "strings", "strconv", "slices",
]);

const JS_KEYWORDS = new Set([
  "async", "await", "break", "case", "catch", "class", "const", "continue",
  "default", "delete", "do", "else", "export", "extends", "false", "finally",
  "for", "from", "function", "if", "import", "in", "instanceof", "let", "new",
  "null", "of", "return", "static", "super", "switch", "this", "throw", "true",
  "try", "typeof", "undefined", "var", "void", "while", "yield",
]);

const JS_TYPES = new Set([
  "Array", "BigInt", "Boolean", "Buffer", "Date", "Error", "Int32Array", "JSON",
  "Map", "Math", "Number", "Object", "Promise", "RegExp", "Set", "String",
  "console", "fs", "process", "parseInt", "parseFloat", "require",
]);

export function normalizeLanguage(lang) {
  const raw = String(lang || "python").trim().toLowerCase();
  if (raw === "cpp" || raw === "c++" || raw === "cpp20" || raw === "c11" || raw === "c" || raw === "cxx" || raw === "cc") {
    return "cpp";
  }
  if (raw === "java" || raw === "java21") return "java";
  if (raw === "rust" || raw === "rs") return "rust";
  if (raw === "go" || raw === "golang") return "go";
  if (raw === "nodejs" || raw === "node" || raw === "js" || raw === "javascript") return "javascript";
  return "python";
}

function getLineCommentPrefix(lang) {
  return normalizeLanguage(lang) === "python" ? "#" : "//";
}

/** Pure helper: toggle line comments across the selected line range, preserving selection. */
export function toggleLineComment(val, start, end, lang) {
  const prefix = getLineCommentPrefix(lang);
  const blockStart = val.lastIndexOf("\n", Math.max(0, start - 1)) + 1;
  let blockEnd = end;
  if (end > start && val[end - 1] === "\n") blockEnd = end - 1;
  const lineEndIdx = val.indexOf("\n", blockEnd);
  const sliceEnd = lineEndIdx === -1 ? val.length : lineEndIdx;
  const lines = val.slice(blockStart, sliceEnd).split("\n");
  const nonEmpty = lines.filter((l) => l.trim().length > 0);
  const allCommented = nonEmpty.length > 0 && nonEmpty.every((l) => l.trimStart().startsWith(prefix));

  let firstDelta = 0;
  let totalDelta = 0;
  const updated = lines.map((line, idx) => {
    if (allCommented) {
      const m = /^([ \t]*)/.exec(line);
      const indent = m ? m[1] : "";
      const rest = line.slice(indent.length);
      if (rest.startsWith(`${prefix} `)) {
        const d = -(prefix.length + 1);
        if (idx === 0) firstDelta = d;
        totalDelta += d;
        return indent + rest.slice(prefix.length + 1);
      }
      if (rest.startsWith(prefix)) {
        const d = -prefix.length;
        if (idx === 0) firstDelta = d;
        totalDelta += d;
        return indent + rest.slice(prefix.length);
      }
      return line;
    }
    if (line.trim().length === 0 && lines.length > 1) return line;
    const m = /^([ \t]*)/.exec(line);
    const indent = m ? m[1] : "";
    const d = prefix.length + 1;
    if (idx === 0) firstDelta = d;
    totalDelta += d;
    return `${indent}${prefix} ${line.slice(indent.length)}`;
  });

  const next = val.slice(0, blockStart) + updated.join("\n") + val.slice(sliceEnd);
  const nextStart = Math.max(blockStart, start + firstDelta);
  const nextEnd = Math.max(nextStart, end + totalDelta);
  return { value: next, start: nextStart, end: nextEnd };
}

/** Pure helper: move selected line block up (-1) or down (+1). */
export function moveSelectedLines(val, start, end, dir) {
  const lines = val.split("\n");
  const lineStarts = [];
  let pos = 0;
  for (let i = 0; i < lines.length; i++) {
    lineStarts.push(pos);
    pos += lines[i].length + 1;
  }
  let firstLine = 0;
  while (firstLine + 1 < lines.length && lineStarts[firstLine + 1] <= start) firstLine++;
  const adjEnd = end > start && val[end - 1] === "\n" ? end - 1 : end;
  let lastLine = firstLine;
  while (lastLine + 1 < lines.length && lineStarts[lastLine + 1] <= adjEnd) lastLine++;

  if (dir < 0 && firstLine === 0) return null;
  if (dir > 0 && lastLine >= lines.length - 1) return null;

  const swapped = lines.slice();
  let shift = 0;
  if (dir < 0) {
    const above = swapped[firstLine - 1];
    swapped.splice(firstLine - 1, 1);
    swapped.splice(lastLine, 0, above);
    shift = -(above.length + 1);
  } else {
    const below = swapped[lastLine + 1];
    swapped.splice(lastLine + 1, 1);
    swapped.splice(firstLine, 0, below);
    shift = below.length + 1;
  }
  return {
    value: swapped.join("\n"),
    start: Math.max(0, start + shift),
    end: Math.max(0, end + shift),
  };
}

const AUTO_PAIRS = { "(": ")", "[": "]", "{": "}", '"': '"', "'": "'" };
const CLOSING_CHARS = new Set([")", "]", "}", '"', "'"]);

/** Pure helper: auto-pair, wrap selection, or skip-over closing delimiter on single-char insert. */
export function applyAutoPairInput(val, start, end, ch) {
  if (!ch || ch.length !== 1) return null;
  if (start === end && CLOSING_CHARS.has(ch) && val[start] === ch) {
    if ((ch !== '"' && ch !== "'") || val[start - 1] !== "\\") {
      return { value: val, start: start + 1, end: start + 1, skipOnly: true };
    }
  }
  const closeCh = AUTO_PAIRS[ch];
  if (!closeCh) return null;
  if (start !== end) {
    const selected = val.slice(start, end);
    return {
      value: val.slice(0, start) + ch + selected + closeCh + val.slice(end),
      start: start + 1,
      end: end + 1,
      skipOnly: false,
    };
  }
  const nextCh = val[start] || "";
  const prevCh = val[start - 1] || "";
  const canPair = !nextCh || /[\s)\]}:,;]/.test(nextCh);
  const quoteGuard = (ch !== '"' && ch !== "'") || (!isIdentPart(prevCh) && prevCh !== "\\");
  if (!canPair || !quoteGuard) return null;
  return {
    value: val.slice(0, start) + ch + closeCh + val.slice(end),
    start: start + 1,
    end: start + 1,
    skipOnly: false,
  };
}

/** Pure helper: delete both characters when pressing Backspace inside an empty auto-closed pair. */
export function applySmartBackspace(val, start, end) {
  if (start !== end || start <= 0) return null;
  const prev = val[start - 1];
  const nextCh = val[start];
  if (AUTO_PAIRS[prev] && AUTO_PAIRS[prev] === nextCh) {
    return {
      value: val.slice(0, start - 1) + val.slice(start + 1),
      start: start - 1,
      end: start - 1,
    };
  }
  return null;
}

/** Pure helper: duplicate selected line block immediately below. */
export function duplicateSelectedLines(val, start, end) {
  const blockStart = val.lastIndexOf("\n", Math.max(0, start - 1)) + 1;
  let blockEnd = end;
  if (end > start && val[end - 1] === "\n") blockEnd = end - 1;
  const lineEndIdx = val.indexOf("\n", blockEnd);
  const sliceEnd = lineEndIdx === -1 ? val.length : lineEndIdx;
  const block = val.slice(blockStart, sliceEnd);
  const insertion = `\n${block}`;
  const next = val.slice(0, sliceEnd) + insertion + val.slice(sliceEnd);
  return {
    value: next,
    start: start + insertion.length,
    end: end + insertion.length,
  };
}

function getLanguageLabel(lang) {
  const n = normalizeLanguage(lang);
  if (n === "cpp") return "C++20";
  if (n === "java") return "Java 21";
  if (n === "rust") return "Rust";
  if (n === "go") return "Go";
  return "Python 3.12";
}

function getFileName(lang) {
  const n = normalizeLanguage(lang);
  if (n === "cpp") return "solution.cpp";
  if (n === "java") return "Main.java";
  if (n === "rust") return "main.rs";
  if (n === "go") return "main.go";
  return "solution.py";
}

function escapeHtml(str) {
  return String(str)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function countLines(str) {
  let count = 1;
  for (let i = 0; i < str.length; i++) {
    if (str.charCodeAt(i) === 10) count++;
  }
  return count;
}

function isIdentStart(ch) {
  return (ch >= "A" && ch <= "Z") || (ch >= "a" && ch <= "z") || ch === "_";
}

function isIdentPart(ch) {
  return isIdentStart(ch) || (ch >= "0" && ch <= "9");
}

function isDigit(ch) {
  return ch >= "0" && ch <= "9";
}

function isHexDigit(ch) {
  return isDigit(ch) || (ch >= "a" && ch <= "f") || (ch >= "A" && ch <= "F");
}

function isAtLineStart(src, index) {
  let i = index - 1;
  while (i >= 0 && (src[i] === " " || src[i] === "\t")) i--;
  return i < 0 || src[i] === "\n";
}

function isFollowedByParen(src, index) {
  let i = index;
  while (i < src.length && (src[i] === " " || src[i] === "\t")) i++;
  return src[i] === "(";
}

function matchOperator(src, index, ops) {
  for (let i = 0; i < ops.length; i++) {
    const op = ops[i];
    if (src.startsWith(op, index)) return op;
  }
  return null;
}

function tokenizePython(src) {
  const tokens = [];
  const len = src.length;
  let i = 0;

  while (i < len) {
    const ch = src[i];

    // Line comment
    if (ch === "#") {
      let end = i + 1;
      while (end < len && src[end] !== "\n") end++;
      tokens.push({ type: "comment", value: src.slice(i, end) });
      i = end;
      continue;
    }

    // Decorator at line start
    if (ch === "@" && isAtLineStart(src, i)) {
      let end = i + 1;
      while (end < len && (isIdentPart(src[end]) || src[end] === ".")) end++;
      if (end > i + 1) {
        tokens.push({ type: "preproc", value: src.slice(i, end) });
        i = end;
        continue;
      }
    }

    // String (with optional r/f/b/u prefix)
    let strStart = i;
    let quotePos = i;
    if (ch === '"' || ch === "'") {
      quotePos = i;
    } else if (isIdentStart(ch)) {
      let p = i;
      while (p < len && p - i < 2 && "rRuUbBfF".includes(src[p])) p++;
      if (p > i && (src[p] === '"' || src[p] === "'")) {
        quotePos = p;
      } else {
        quotePos = -1;
      }
    } else {
      quotePos = -1;
    }

    if (quotePos !== -1) {
      const q = src[quotePos];
      const triple = src[quotePos + 1] === q && src[quotePos + 2] === q;
      let end = quotePos + (triple ? 3 : 1);
      while (end < len) {
        if (src[end] === "\\") {
          end += 2;
          continue;
        }
        if (triple) {
          if (src[end] === q && src[end + 1] === q && src[end + 2] === q) {
            end += 3;
            break;
          }
        } else {
          if (src[end] === "\n") break;
          if (src[end] === q) {
            end += 1;
            break;
          }
        }
        end++;
      }
      tokens.push({ type: "string", value: src.slice(strStart, end) });
      i = end;
      continue;
    }

    // Numeric literal
    if (isDigit(ch) || (ch === "." && isDigit(src[i + 1]))) {
      let end = i;
      if (ch === "0" && (src[i + 1] === "x" || src[i + 1] === "X")) {
        end += 2;
        while (end < len && (isHexDigit(src[end]) || src[end] === "_")) end++;
      } else if (ch === "0" && (src[i + 1] === "b" || src[i + 1] === "B")) {
        end += 2;
        while (end < len && (src[end] === "0" || src[end] === "1" || src[end] === "_")) end++;
      } else if (ch === "0" && (src[i + 1] === "o" || src[i + 1] === "O")) {
        end += 2;
        while (end < len && ((src[end] >= "0" && src[end] <= "7") || src[end] === "_")) end++;
      } else {
        while (end < len && (isDigit(src[end]) || src[end] === "_")) end++;
        if (src[end] === "." && src[end + 1] !== ".") {
          end++;
          while (end < len && (isDigit(src[end]) || src[end] === "_")) end++;
        }
        if (src[end] === "e" || src[end] === "E") {
          let ePos = end + 1;
          if (src[ePos] === "+" || src[ePos] === "-") ePos++;
          if (isDigit(src[ePos])) {
            end = ePos;
            while (end < len && (isDigit(src[end]) || src[end] === "_")) end++;
          }
        }
        if (src[end] === "j" || src[end] === "J") end++;
      }
      tokens.push({ type: "number", value: src.slice(i, end) });
      i = end;
      continue;
    }

    // Identifier / Keyword / Builtin / Function call
    if (isIdentStart(ch)) {
      let end = i + 1;
      while (end < len && isIdentPart(src[end])) end++;
      const word = src.slice(i, end);
      if (PYTHON_KEYWORDS.has(word)) {
        tokens.push({ type: "keyword", value: word });
      } else if (PYTHON_BUILTINS.has(word)) {
        tokens.push({ type: "type", value: word });
      } else if (isFollowedByParen(src, end)) {
        tokens.push({ type: "fn", value: word });
      } else {
        tokens.push({ type: "plain", value: word });
      }
      i = end;
      continue;
    }

    // Operators
    const op = matchOperator(src, i, PY_OPERATORS);
    if (op) {
      tokens.push({ type: "operator", value: op });
      i += op.length;
      continue;
    }

    // Plain character (whitespace, brackets, commas, etc.)
    let end = i + 1;
    while (
      end < len &&
      !isIdentStart(src[end]) &&
      !isDigit(src[end]) &&
      src[end] !== "#" &&
      src[end] !== '"' &&
      src[end] !== "'" &&
      src[end] !== "@" &&
      src[end] !== "." &&
      !matchOperator(src, end, PY_OPERATORS)
    ) {
      end++;
    }
    tokens.push({ type: "plain", value: src.slice(i, end) });
    i = end;
  }

  return tokens;
}

function tokenizeCpp(src) {
  const tokens = [];
  const len = src.length;
  let i = 0;

  while (i < len) {
    const ch = src[i];

    // Single-line comment
    if (ch === "/" && src[i + 1] === "/") {
      let end = i + 2;
      while (end < len && src[end] !== "\n") end++;
      tokens.push({ type: "comment", value: src.slice(i, end) });
      i = end;
      continue;
    }

    // Block comment
    if (ch === "/" && src[i + 1] === "*") {
      let end = i + 2;
      while (end < len && !(src[end] === "*" && src[end + 1] === "/")) end++;
      end = end < len ? end + 2 : len;
      tokens.push({ type: "comment", value: src.slice(i, end) });
      i = end;
      continue;
    }

    // Preprocessor directive at line start (#include, #define, etc.)
    if (ch === "#" && isAtLineStart(src, i)) {
      let end = i + 1;
      while (end < len && (src[end] === " " || src[end] === "\t")) end++;
      const dirStart = end;
      while (end < len && isIdentPart(src[end])) end++;
      const dirName = src.slice(dirStart, end);
      if (CPP_DIRECTIVES.has(dirName)) {
        tokens.push({ type: "preproc", value: src.slice(i, end) });
        i = end;
        if (dirName === "include") {
          let wsEnd = i;
          while (wsEnd < len && (src[wsEnd] === " " || src[wsEnd] === "\t")) wsEnd++;
          if (wsEnd > i) {
            tokens.push({ type: "plain", value: src.slice(i, wsEnd) });
            i = wsEnd;
          }
          if (src[i] === "<" || src[i] === '"') {
            const closeChar = src[i] === "<" ? ">" : '"';
            let hEnd = i + 1;
            while (hEnd < len && src[hEnd] !== closeChar && src[hEnd] !== "\n") hEnd++;
            if (src[hEnd] === closeChar) hEnd++;
            tokens.push({ type: "string", value: src.slice(i, hEnd) });
            i = hEnd;
          }
        }
        continue;
      }
    }

    // C++ raw string literal: R"delim(...)delim" (with optional u8/u/U/L prefix)
    if (ch === "R" || ch === "L" || ch === "u" || ch === "U") {
      let p = i;
      if (src.startsWith("u8", p)) p += 2;
      else if (ch === "L" || ch === "u" || ch === "U") p += 1;
      if (src[p] === "R" && src[p + 1] === '"') {
        let dEnd = p + 2;
        while (dEnd < len && src[dEnd] !== "(" && src[dEnd] !== "\n" && dEnd - (p + 2) <= 16) {
          dEnd++;
        }
        if (src[dEnd] === "(") {
          const delim = src.slice(p + 2, dEnd);
          const closer = `)${delim}"`;
          const closeIdx = src.indexOf(closer, dEnd + 1);
          const end = closeIdx === -1 ? len : closeIdx + closer.length;
          tokens.push({ type: "string", value: src.slice(i, end) });
          i = end;
          continue;
        }
      }
      // Standard prefixed string/char literal: u8"...", L'...'
      if (p > i && (src[p] === '"' || src[p] === "'")) {
        const q = src[p];
        let end = p + 1;
        while (end < len) {
          if (src[end] === "\\") {
            end += 2;
            continue;
          }
          if (src[end] === "\n") break;
          if (src[end] === q) {
            end += 1;
            break;
          }
          end++;
        }
        tokens.push({ type: "string", value: src.slice(i, end) });
        i = end;
        continue;
      }
    }

    // Standard string or character literal
    if (ch === '"' || ch === "'") {
      const q = ch;
      let end = i + 1;
      while (end < len) {
        if (src[end] === "\\") {
          end += 2;
          continue;
        }
        if (src[end] === "\n") break;
        if (src[end] === q) {
          end += 1;
          break;
        }
        end++;
      }
      tokens.push({ type: "string", value: src.slice(i, end) });
      i = end;
      continue;
    }

    // Numeric literal (supports hex, binary, floats, digit separators ', integer/float suffixes)
    if (isDigit(ch) || (ch === "." && isDigit(src[i + 1]))) {
      let end = i;
      if (ch === "0" && (src[i + 1] === "x" || src[i + 1] === "X")) {
        end += 2;
        while (end < len && (isHexDigit(src[end]) || src[end] === "'")) end++;
      } else if (ch === "0" && (src[i + 1] === "b" || src[i + 1] === "B")) {
        end += 2;
        while (end < len && (src[end] === "0" || src[end] === "1" || src[end] === "'")) end++;
      } else {
        while (end < len && (isDigit(src[end]) || src[end] === "'")) end++;
        if (src[end] === "." && src[end + 1] !== ".") {
          end++;
          while (end < len && (isDigit(src[end]) || src[end] === "'")) end++;
        }
        if (src[end] === "e" || src[end] === "E") {
          let ePos = end + 1;
          if (src[ePos] === "+" || src[ePos] === "-") ePos++;
          if (isDigit(src[ePos])) {
            end = ePos;
            while (end < len && (isDigit(src[end]) || src[end] === "'")) end++;
          }
        }
      }
      while (end < len && "uUlLfF".includes(src[end])) end++;
      tokens.push({ type: "number", value: src.slice(i, end) });
      i = end;
      continue;
    }

    // Identifier / Keyword / Builtin / Function call
    if (isIdentStart(ch)) {
      let end = i + 1;
      while (end < len && isIdentPart(src[end])) end++;
      const word = src.slice(i, end);
      if (CPP_KEYWORDS.has(word)) {
        tokens.push({ type: "keyword", value: word });
      } else if (CPP_BUILTINS.has(word)) {
        tokens.push({ type: "type", value: word });
      } else if (isFollowedByParen(src, end)) {
        tokens.push({ type: "fn", value: word });
      } else {
        tokens.push({ type: "plain", value: word });
      }
      i = end;
      continue;
    }

    // Operators
    const op = matchOperator(src, i, CPP_OPERATORS);
    if (op) {
      tokens.push({ type: "operator", value: op });
      i += op.length;
      continue;
    }

    // Plain character
    let end = i + 1;
    while (
      end < len &&
      !isIdentStart(src[end]) &&
      !isDigit(src[end]) &&
      src[end] !== "/" &&
      src[end] !== "#" &&
      src[end] !== '"' &&
      src[end] !== "'" &&
      src[end] !== "." &&
      !matchOperator(src, end, CPP_OPERATORS)
    ) {
      end++;
    }
    tokens.push({ type: "plain", value: src.slice(i, end) });
    i = end;
  }

  return tokens;
}

function tokenizeCLike(src, keywords, types) {
  const tokens = [];
  const len = src.length;
  let i = 0;
  while (i < len) {
    const ch = src[i];
    if (ch === "/" && src[i + 1] === "/") {
      let end = i + 2;
      while (end < len && src[end] !== "\n") end++;
      tokens.push({ type: "comment", value: src.slice(i, end) });
      i = end;
      continue;
    }
    if (ch === "/" && src[i + 1] === "*") {
      let end = i + 2;
      while (end < len && !(src[end] === "*" && src[end + 1] === "/")) end++;
      end = Math.min(len, end + 2);
      tokens.push({ type: "comment", value: src.slice(i, end) });
      i = end;
      continue;
    }
    if (ch === '"' || ch === "'" || ch === "`") {
      const q = ch;
      let end = i + 1;
      while (end < len) {
        if (q !== "`" && src[end] === "\\") {
          end += 2;
          continue;
        }
        if (src[end] === q) {
          end++;
          break;
        }
        if (q !== "`" && src[end] === "\n") break;
        end++;
      }
      tokens.push({ type: "string", value: src.slice(i, end) });
      i = end;
      continue;
    }
    if (isDigit(ch)) {
      let end = i + 1;
      while (end < len && (isIdentPart(src[end]) || src[end] === ".")) end++;
      tokens.push({ type: "number", value: src.slice(i, end) });
      i = end;
      continue;
    }
    if (isIdentStart(ch)) {
      let end = i + 1;
      while (end < len && isIdentPart(src[end])) end++;
      const word = src.slice(i, end);
      let type = "plain";
      if (keywords.has(word)) type = "keyword";
      else if (types.has(word)) type = "type";
      else if (isFollowedByParen(src, end)) type = "func";
      tokens.push({ type, value: word });
      i = end;
      continue;
    }
    const op = matchOperator(src, i, CPP_OPERATORS);
    if (op) {
      tokens.push({ type: "operator", value: op });
      i += op.length;
      continue;
    }
    tokens.push({ type: "plain", value: ch });
    i++;
  }
  return tokens;
}

export function tokenizeCode(code, language) {
  const src = String(code ?? "").replace(/\r\n?/g, "\n");
  const norm = normalizeLanguage(language);
  if (norm === "cpp") return tokenizeCpp(src);
  if (norm === "java") return tokenizeCLike(src, JAVA_KEYWORDS, JAVA_TYPES);
  if (norm === "rust") return tokenizeCLike(src, RUST_KEYWORDS, RUST_TYPES);
  if (norm === "go") return tokenizeCLike(src, GO_KEYWORDS, GO_TYPES);
  if (norm === "javascript") return tokenizeCLike(src, JS_KEYWORDS, JS_TYPES);
  return tokenizePython(src);
}

export function highlightCode(code, language) {
  const src = String(code ?? "").replace(/\r\n?/g, "\n");
  const tokens = tokenizeCode(src, language);
  const parts = new Array(tokens.length);
  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];
    const escaped = escapeHtml(tok.value);
    parts[i] = tok.type === "plain" ? escaped : `<span class="tok-${tok.type}">${escaped}</span>`;
  }
  // Ensure trailing empty line renders with full line-height in <pre><code>
  if (src.length === 0 || src.endsWith("\n")) {
    parts.push(" ");
  }
  return parts.join("");
}

function getCursorLineCol(text, offset) {
  const safeOffset = Math.max(0, Math.min(offset, text.length));
  let line = 1;
  let lastNewline = -1;
  for (let i = 0; i < safeOffset; i++) {
    if (text.charCodeAt(i) === 10) {
      line++;
      lastNewline = i;
    }
  }
  return { line, col: safeOffset - lastNewline };
}

function fallbackCopyText(text) {
  if (typeof document === "undefined" || !document.body) return false;
  const prevActive = document.activeElement;
  const helper = document.createElement("textarea");
  helper.value = text;
  helper.setAttribute("readonly", "");
  helper.setAttribute("aria-hidden", "true");
  helper.style.position = "fixed";
  helper.style.left = "-9999px";
  helper.style.top = "0";
  helper.style.opacity = "0";
  helper.style.pointerEvents = "none";
  document.body.appendChild(helper);
  try {
    helper.focus({ preventScroll: true });
    helper.select();
    helper.setSelectionRange(0, text.length);
    return document.execCommand("copy");
  } catch (_) {
    return false;
  } finally {
    if (helper.parentNode) helper.parentNode.removeChild(helper);
    if (prevActive && typeof prevActive.focus === "function") {
      try {
        prevActive.focus({ preventScroll: true });
      } catch (_) {
        // Ignore focus restore failures in restricted environments
      }
    }
  }
}

export async function copyToClipboard(text) {
  const value = String(text ?? "");
  const clip = typeof navigator !== "undefined" ? navigator.clipboard : null;
  if (clip && typeof clip.writeText === "function") {
    try {
      await clip.writeText(value);
      return true;
    } catch (_) {
      // Fall through to execCommand fallback on insecure origins or permission denials
    }
  }
  return fallbackCopyText(value);
}

export function mountCodeEditor(container, options = {}) {
  if (!container) {
    throw new Error("mountCodeEditor requires a valid DOM container element");
  }

  const existing = MOUNTED_INSTANCES.get(container);
  if (existing) {
    existing.destroy();
  }

  const {
    language = "python",
    value = "",
    onChange = null,
    onSubmit = null,
    onRunSample = null,
    onReset = null,
    id = "code-editor",
    ariaLabel = "源码输入区",
    readOnly = false,
    showSubmitHint = true,
  } = options;

  let currentLang = normalizeLanguage(language);
  let renderedLineCount = 0;
  let activeLine = 1;
  let copyTimer = null;
  let resetArmTimer = null;
  let resetArmed = false;
  let scrollRafId = null;
  let cachedMetrics = null;
  let lastHighlightedCode = null;
  let lastHighlightedLang = null;
  let lastCaretKey = "";
  let resizeObserver = null;
  let destroyed = false;

  const root = document.createElement("div");
  root.className = "cn-editor";
  root.dataset.lang = currentLang;

  root.innerHTML = `
    <div class="cn-editor__header">
      <div class="cn-editor__filetab">
        <span class="cn-editor__filename">${escapeHtml(getFileName(currentLang))}</span>
      </div>
    </div>
    <div class="cn-editor__workspace">
      <div class="cn-editor__gutter-wrap" aria-hidden="true">
        <div class="cn-editor__gutter"></div>
      </div>
      <div class="cn-editor__stage">
        <div class="cn-editor__active-line" aria-hidden="true"></div>
        <pre class="cn-editor__highlight" aria-hidden="true"><code class="cn-editor__code"></code></pre>
        <textarea
          id="${escapeHtml(id)}"
          class="cn-editor__textarea"
          aria-label="${escapeHtml(ariaLabel)}"
          spellcheck="false"
          autocapitalize="off"
          autocomplete="off"
          autocorrect="off"
          wrap="off"
        ></textarea>
      </div>
    </div>
    <div class="cn-editor__status" role="region" aria-label="编辑器状态栏">
      <div class="cn-editor__status-left">
        <span class="cn-editor__stat cn-editor__cursor">Ln 1, Col 1</span>
        <span class="cn-editor__sep" aria-hidden="true"></span>
        <span class="cn-editor__stat cn-editor__lines">${escapeHtml(tr("1 行"))}</span>
        <span class="cn-editor__sep" aria-hidden="true"></span>
        <span class="cn-editor__stat cn-editor__indent">${escapeHtml(tr("4 空格"))}</span>
        <span class="cn-editor__sep" aria-hidden="true"></span>
        <span class="cn-editor__lang-badge">${escapeHtml(getLanguageLabel(currentLang))}</span>
      </div>
      <div class="cn-editor__status-right">
        ${showSubmitHint && typeof onRunSample === "function" ? `<span class="cn-editor__shortcut"><kbd class="cn-editor__kbd">⌘'</kbd><span class="cn-editor__run-label">${escapeHtml(tr("试跑"))}</span></span>` : ""}
        ${showSubmitHint ? `<span class="cn-editor__shortcut"><kbd class="cn-editor__kbd">⌘↵</kbd><span class="cn-editor__submit-label">${escapeHtml(tr("提交"))}</span></span>` : ""}
        <button class="cn-editor__btn cn-editor__btn--copy" type="button" data-editor-action="copy">${escapeHtml(tr("复制"))}</button>
        <button class="cn-editor__btn cn-editor__btn--reset" type="button" data-editor-action="reset">${escapeHtml(tr("重置"))}</button>
      </div>
    </div>
  `;

  container.textContent = "";
  container.appendChild(root);

  const fileNameEl = root.querySelector(".cn-editor__filename");
  const gutterEl = root.querySelector(".cn-editor__gutter");
  const activeLineEl = root.querySelector(".cn-editor__active-line");
  const highlightEl = root.querySelector(".cn-editor__highlight");
  const codeEl = root.querySelector(".cn-editor__code");
  const textarea = root.querySelector(".cn-editor__textarea");
  const cursorStatEl = root.querySelector(".cn-editor__cursor");
  const linesStatEl = root.querySelector(".cn-editor__lines");
  const indentStatEl = root.querySelector(".cn-editor__indent");
  const runLabelEl = root.querySelector(".cn-editor__run-label");
  const submitLabelEl = root.querySelector(".cn-editor__submit-label");
  const langBadgeEl = root.querySelector(".cn-editor__lang-badge");
  const copyBtn = root.querySelector('[data-editor-action="copy"]');
  const resetBtn = root.querySelector('[data-editor-action="reset"]');

  if (readOnly) {
    textarea.readOnly = true;
    resetBtn.disabled = true;
  }

  function measureLineMetrics() {
    const cs = window.getComputedStyle(textarea);
    const lineHeight = parseFloat(cs.lineHeight) || 23;
    const padTop = (parseFloat(cs.paddingTop) || 16) + (parseFloat(cs.borderTopWidth) || 0);
    cachedMetrics = { lineHeight, padTop };
    return cachedMetrics;
  }

  function getLineMetrics() {
    return cachedMetrics || measureLineMetrics();
  }

  function invalidateMetrics() {
    cachedMetrics = null;
  }

  function updateActiveLineBand(scrollTop = textarea.scrollTop) {
    const { lineHeight, padTop } = getLineMetrics();
    const y = padTop + (activeLine - 1) * lineHeight - scrollTop;
    activeLineEl.style.setProperty("--cn-active-y", `${y}px`);
  }

  function syncGutterLines(totalLines) {
    if (totalLines === renderedLineCount) return;
    if (totalLines > renderedLineCount) {
      const frag = document.createDocumentFragment();
      for (let n = renderedLineCount + 1; n <= totalLines; n++) {
        const div = document.createElement("div");
        div.className = n === activeLine ? "cn-editor__gutter-line is-active" : "cn-editor__gutter-line";
        div.textContent = String(n);
        frag.appendChild(div);
      }
      gutterEl.appendChild(frag);
    } else {
      while (gutterEl.childElementCount > totalLines) {
        gutterEl.removeChild(gutterEl.lastElementChild);
      }
    }
    renderedLineCount = totalLines;
  }

  function updateGutterActiveClass(prevLine, nextLine) {
    if (prevLine === nextLine) return;
    const prevNode = gutterEl.children[prevLine - 1];
    if (prevNode) prevNode.classList.remove("is-active");
    const nextNode = gutterEl.children[nextLine - 1];
    if (nextNode) nextNode.classList.add("is-active");
  }

  function syncScrollImmediate() {
    scrollRafId = null;
    if (destroyed) return;
    const st = textarea.scrollTop;
    const sl = textarea.scrollLeft;
    highlightEl.scrollTop = st;
    highlightEl.scrollLeft = sl;
    gutterEl.scrollTop = st;
    updateActiveLineBand(st);
  }

  function syncScroll() {
    if (scrollRafId !== null) return;
    if (typeof window.requestAnimationFrame === "function") {
      scrollRafId = window.requestAnimationFrame(syncScrollImmediate);
    } else {
      syncScrollImmediate();
    }
  }

  function updateCursorStatus({ skipBand = false, force = false } = {}) {
    const val = textarea.value;
    const caret =
      textarea.selectionDirection === "backward"
        ? textarea.selectionStart
        : textarea.selectionEnd;
    const caretKey = `${caret}:${val.length}`;
    if (!force && caretKey === lastCaretKey) {
      return;
    }
    lastCaretKey = caretKey;
    const { line, col } = getCursorLineCol(val, caret);
    const prevLine = activeLine;
    activeLine = line;
    updateGutterActiveClass(prevLine, activeLine);
    cursorStatEl.textContent = `Ln ${line}, Col ${col}`;
    if (!skipBand) {
      updateActiveLineBand();
    }
  }

  function renderCode() {
    const normalized = textarea.value.replace(/\r\n?/g, "\n");
    if (normalized !== lastHighlightedCode || currentLang !== lastHighlightedLang) {
      const lineCount = countLines(normalized);
      codeEl.innerHTML = highlightCode(normalized, currentLang);
      lastHighlightedCode = normalized;
      lastHighlightedLang = currentLang;
      syncGutterLines(lineCount);
      linesStatEl.textContent = tr(`${lineCount} 行`);
    }
    updateCursorStatus({ skipBand: true, force: true });
    syncScrollImmediate();
  }

  function emitChange() {
    renderCode();
    if (typeof onChange === "function") {
      onChange(textarea.value);
    }
  }

  function applyEdit(nextValue, selStart, selEnd = selStart) {
    textarea.value = nextValue;
    textarea.setSelectionRange(selStart, selEnd);
    emitChange();
  }

  function handleTab(shiftKey) {
    const val = textarea.value;
    const start = textarea.selectionStart;
    const end = textarea.selectionEnd;
    const hasMultilineSelection = start !== end && val.slice(start, end).includes("\n");

    if (!shiftKey && !hasMultilineSelection) {
      const next = val.slice(0, start) + "    " + val.slice(end);
      applyEdit(next, start + 4);
      return;
    }

    const blockStart = val.lastIndexOf("\n", Math.max(0, start - 1)) + 1;
    let blockEnd = end;
    if (end > start && val[end - 1] === "\n") {
      blockEnd = end - 1;
    }
    const lineEndIdx = val.indexOf("\n", blockEnd);
    const sliceEnd = lineEndIdx === -1 ? val.length : lineEndIdx;
    const block = val.slice(blockStart, sliceEnd);
    const lines = block.split("\n");

    if (!shiftKey) {
      const indented = lines.map((line) => "    " + line).join("\n");
      const next = val.slice(0, blockStart) + indented + val.slice(sliceEnd);
      const nextStart = start + 4;
      const nextEnd = end + lines.length * 4;
      applyEdit(next, nextStart, nextEnd);
      return;
    }

    let firstDelta = 0;
    let totalDelta = 0;
    const unindented = lines.map((line, idx) => {
      let remove = 0;
      if (line.startsWith("\t")) {
        remove = 1;
      } else {
        while (remove < 4 && line[remove] === " ") remove++;
      }
      if (idx === 0) firstDelta = remove;
      totalDelta += remove;
      return line.slice(remove);
    }).join("\n");

    if (totalDelta === 0) return;

    const next = val.slice(0, blockStart) + unindented + val.slice(sliceEnd);
    const nextStart = Math.max(blockStart, start - firstDelta);
    const nextEnd = Math.max(nextStart, end - totalDelta);
    applyEdit(next, nextStart, nextEnd);
  }

  function handleEnter() {
    const val = textarea.value;
    const start = textarea.selectionStart;
    const end = textarea.selectionEnd;
    const lineStart = val.lastIndexOf("\n", Math.max(0, start - 1)) + 1;
    const beforeCursor = val.slice(lineStart, start);
    const indentMatch = /^[ \t]*/.exec(beforeCursor);
    const baseIndent = indentMatch ? indentMatch[0] : "";
    const trimmedBefore = beforeCursor.trimEnd();
    const afterChar = val[end] || "";

    const isCStyle = currentLang === "cpp" || currentLang === "java" || currentLang === "rust" || currentLang === "go";
    const shouldIndentMore =
      (currentLang === "python" && trimmedBefore.endsWith(":")) ||
      (isCStyle && trimmedBefore.endsWith("{"));

    if (isCStyle && trimmedBefore.endsWith("{") && afterChar === "}") {
      const insertion = `\n${baseIndent}    \n${baseIndent}`;
      const next = val.slice(0, start) + insertion + val.slice(end);
      const caretPos = start + 1 + baseIndent.length + 4;
      applyEdit(next, caretPos);
      return;
    }

    const nextIndent = shouldIndentMore ? `${baseIndent}    ` : baseIndent;
    const insertion = `\n${nextIndent}`;
    const next = val.slice(0, start) + insertion + val.slice(end);
    applyEdit(next, start + insertion.length);
  }

  // WCAG 2.1.2 no-keyboard-trap: press Escape then Tab (or Ctrl+M to toggle) to move focus out.
  let escapeTabOnce = false;
  let tabMovesFocus = false;

  function onTextareaKeyDown(e) {
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && e.key === "Enter") {
      e.preventDefault();
      if (typeof onRunSample === "function") onRunSample(textarea.value);
      return;
    }

    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key === "'") {
      e.preventDefault();
      if (typeof onRunSample === "function") onRunSample(textarea.value);
      return;
    }

    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key === "Enter") {
      e.preventDefault();
      if (typeof onSubmit === "function") {
        onSubmit(textarea.value);
      }
      return;
    }

    if (e.key === "Escape") {
      escapeTabOnce = true;
      return;
    }

    if (e.ctrlKey && !e.metaKey && !e.altKey && (e.key === "m" || e.key === "M")) {
      e.preventDefault();
      tabMovesFocus = !tabMovesFocus;
      return;
    }

    if (textarea.readOnly) return;

    // Toggle line comment (Cmd/Ctrl + /)
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key === "/") {
      e.preventDefault();
      const res = toggleLineComment(textarea.value, textarea.selectionStart, textarea.selectionEnd, currentLang);
      applyEdit(res.value, res.start, res.end);
      return;
    }

    // Duplicate line(s) (Cmd/Ctrl + Shift + D)
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === "d") {
      e.preventDefault();
      const res = duplicateSelectedLines(textarea.value, textarea.selectionStart, textarea.selectionEnd);
      applyEdit(res.value, res.start, res.end);
      return;
    }

    // Move line(s) up / down (Alt + ArrowUp / ArrowDown)
    if (e.altKey && !e.ctrlKey && !e.metaKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
      e.preventDefault();
      const res = moveSelectedLines(
        textarea.value,
        textarea.selectionStart,
        textarea.selectionEnd,
        e.key === "ArrowUp" ? -1 : 1,
      );
      if (res) applyEdit(res.value, res.start, res.end);
      return;
    }

    if (e.key === "Tab") {
      if (escapeTabOnce || tabMovesFocus) {
        escapeTabOnce = false;
        return;
      }
      e.preventDefault();
      handleTab(e.shiftKey);
      return;
    }
    escapeTabOnce = false;

    if (e.key === "Enter" && !e.shiftKey && !e.altKey) {
      e.preventDefault();
      handleEnter();
    }
  }

  function onTextareaBeforeInput(e) {
    if (textarea.readOnly || e.isComposing) return;
    if (e.inputType === "insertText" && typeof e.data === "string" && e.data.length === 1) {
      const res = applyAutoPairInput(textarea.value, textarea.selectionStart, textarea.selectionEnd, e.data);
      if (!res) return;
      e.preventDefault();
      if (res.skipOnly) {
        textarea.setSelectionRange(res.start, res.end);
        updateCursorStatus();
      } else {
        applyEdit(res.value, res.start, res.end);
      }
      return;
    }
    if (e.inputType === "deleteContentBackward") {
      const res = applySmartBackspace(textarea.value, textarea.selectionStart, textarea.selectionEnd);
      if (!res) return;
      e.preventDefault();
      applyEdit(res.value, res.start, res.end);
    }
  }

  function onTextareaInput() {
    emitChange();
  }

  function onTextareaScroll() {
    syncScroll();
  }

  function onCursorActivity() {
    updateCursorStatus();
  }

  function onDocumentSelectionChange() {
    if (!destroyed && document.activeElement === textarea) {
      updateCursorStatus();
    }
  }

  function onGutterWheel(e) {
    if (!e.deltaY && !e.deltaX) return;
    textarea.scrollTop += e.deltaY;
    textarea.scrollLeft += e.deltaX;
    syncScroll();
  }

  function onCopyClick() {
    const text = textarea.value;
    const markCopied = () => {
      if (destroyed) return;
      copyBtn.textContent = tr("已复制");
      copyBtn.classList.add("is-copied");
      if (copyTimer) window.clearTimeout(copyTimer);
      copyTimer = window.setTimeout(() => {
        if (destroyed) return;
        copyBtn.textContent = tr("复制");
        copyBtn.classList.remove("is-copied");
        copyTimer = null;
      }, 1500);
    };

    copyToClipboard(text).then(markCopied);
  }

  function disarmResetBtn() {
    resetArmed = false;
    if (resetArmTimer) {
      window.clearTimeout(resetArmTimer);
      resetArmTimer = null;
    }
    if (!destroyed) {
      resetBtn.classList.remove("is-confirm-armed");
      resetBtn.textContent = tr("重置");
    }
  }

  function onResetClick() {
    if (typeof onReset !== "function") return;
    if (!resetArmed && textarea.value.trim().length > 0) {
      resetArmed = true;
      resetBtn.classList.add("is-confirm-armed");
      resetBtn.textContent = tr("确认重置？");
      if (resetArmTimer) window.clearTimeout(resetArmTimer);
      resetArmTimer = window.setTimeout(disarmResetBtn, 3200);
      return;
    }
    disarmResetBtn();
    const result = onReset();
    if (typeof result === "string") {
      textarea.value = result.replace(/\r\n?/g, "\n");
      textarea.setSelectionRange(0, 0);
      textarea.scrollTop = 0;
      textarea.scrollLeft = 0;
      emitChange();
    }
  }

  textarea.addEventListener("keydown", onTextareaKeyDown);
  textarea.addEventListener("beforeinput", onTextareaBeforeInput);
  textarea.addEventListener("input", onTextareaInput);
  textarea.addEventListener("scroll", onTextareaScroll, { passive: true });
  textarea.addEventListener("keyup", onCursorActivity);
  textarea.addEventListener("click", onCursorActivity);
  textarea.addEventListener("mouseup", onCursorActivity);
  textarea.addEventListener("focus", onCursorActivity);
  textarea.addEventListener("select", onCursorActivity);
  document.addEventListener("selectionchange", onDocumentSelectionChange);
  gutterEl.addEventListener("wheel", onGutterWheel, { passive: true });
  copyBtn.addEventListener("click", onCopyClick);
  resetBtn.addEventListener("click", onResetClick);
  window.addEventListener("resize", invalidateMetrics, { passive: true });
  if (typeof ResizeObserver === "function") {
    resizeObserver = new ResizeObserver(() => {
      invalidateMetrics();
      if (!destroyed) updateActiveLineBand();
    });
    resizeObserver.observe(textarea);
  }

  // Initialize content
  const initialCode = String(value ?? "").replace(/\r\n?/g, "\n");
  textarea.value = initialCode;
  textarea.defaultValue = initialCode;
  try { textarea.setSelectionRange(0, 0); } catch {}
  textarea.scrollTop = 0;
  textarea.scrollLeft = 0;
  renderCode();

  const api = {
    isMountedIn(el) {
      return !destroyed && Boolean(el && el.contains(root));
    },

    updateLocale() {
      if (destroyed) return;
      const lineCount = countLines(textarea.value.replace(/\r\n?/g, "\n"));
      linesStatEl.textContent = tr(`${lineCount} 行`);
      if (indentStatEl) indentStatEl.textContent = tr("4 空格");
      if (runLabelEl) runLabelEl.textContent = tr("试跑");
      if (submitLabelEl) submitLabelEl.textContent = tr("提交");
      copyBtn.textContent = copyBtn.classList.contains("is-copied") ? tr("已复制") : tr("复制");
      resetBtn.textContent = resetArmed ? tr("确认重置？") : tr("重置");
      textarea.setAttribute("aria-label", tr(ariaLabel));
    },

    setLanguage(nextLang) {
      if (destroyed) return;
      currentLang = normalizeLanguage(nextLang);
      root.dataset.lang = currentLang;
      fileNameEl.textContent = getFileName(currentLang);
      langBadgeEl.textContent = getLanguageLabel(currentLang);
      renderCode();
    },

    setValue(nextCode) {
      if (destroyed) return;
      const normalized = String(nextCode ?? "").replace(/\r\n?/g, "\n");
      textarea.value = normalized;
      textarea.defaultValue = normalized;
      try { textarea.setSelectionRange(0, 0); } catch {}
      textarea.scrollTop = 0;
      textarea.scrollLeft = 0;
      renderCode();
    },

    getValue() {
      return textarea.value;
    },

    focus() {
      if (destroyed) return;
      textarea.focus();
      updateCursorStatus();
    },

    refreshMetrics() {
      if (destroyed) return;
      invalidateMetrics();
      updateActiveLineBand();
    },

    destroy() {
      if (destroyed) return;
      destroyed = true;
      if (copyTimer) {
        window.clearTimeout(copyTimer);
        copyTimer = null;
      }
      if (resetArmTimer) {
        window.clearTimeout(resetArmTimer);
        resetArmTimer = null;
      }
      if (scrollRafId !== null && typeof window.cancelAnimationFrame === "function") {
        window.cancelAnimationFrame(scrollRafId);
        scrollRafId = null;
      }
      if (resizeObserver) {
        resizeObserver.disconnect();
        resizeObserver = null;
      }
      window.removeEventListener("resize", invalidateMetrics);
      textarea.removeEventListener("keydown", onTextareaKeyDown);
      textarea.removeEventListener("beforeinput", onTextareaBeforeInput);
      textarea.removeEventListener("input", onTextareaInput);
      textarea.removeEventListener("scroll", onTextareaScroll);
      textarea.removeEventListener("keyup", onCursorActivity);
      textarea.removeEventListener("click", onCursorActivity);
      textarea.removeEventListener("mouseup", onCursorActivity);
      textarea.removeEventListener("focus", onCursorActivity);
      textarea.removeEventListener("select", onCursorActivity);
      document.removeEventListener("selectionchange", onDocumentSelectionChange);
      gutterEl.removeEventListener("wheel", onGutterWheel);
      copyBtn.removeEventListener("click", onCopyClick);
      resetBtn.removeEventListener("click", onResetClick);
      if (root.parentNode === container) {
        container.removeChild(root);
      }
      if (MOUNTED_INSTANCES.get(container) === api) {
        MOUNTED_INSTANCES.delete(container);
      }
    },
  };

  MOUNTED_INSTANCES.set(container, api);
  return api;
}
