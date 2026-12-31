// CodeNexus V2 Zero-Dependency Multi-Format Problem Importer (Chrome 109+ Compatible)
// Supports: Hydro / UOJ / NOI .zip, FreeProblemSet (FPS) .xml, CodeNexus .json, Markdown, and loose .in/.out/.ans

export const MAX_DRAFT_PACKAGE_BYTES = 128 * 1024 * 1024;
export const MAX_HIDDEN_CASES = 256;
export const MAX_REFERENCE_SOLUTIONS = 4;
export const MAX_ZIP_FILE_BYTES = 128 * 1024 * 1024;
export const MAX_ZIP_ENTRIES = 1024;
export const MAX_ZIP_ENTRY_BYTES = 16 * 1024 * 1024;
export const MAX_ZIP_TOTAL_BYTES = 160 * 1024 * 1024;
export const MAX_ZIP_COMPRESSION_RATIO = 100;
const MAX_ZIP_RATIO_CHECK_THRESHOLD = 1024 * 1024;
export const MAX_IMPORT_TEXT_BYTES = 128 * 1024 * 1024;
export const MAX_IMPORT_ITEMS = 200;

const FORBIDDEN_KEYS = new Set(["__proto__", "constructor", "prototype"]);

function isForbiddenKey(key) {
  return FORBIDDEN_KEYS.has(String(key));
}

function safeJsonParse(rawText) {
  const str = String(rawText ?? "");
  if (str.length > MAX_IMPORT_TEXT_BYTES) {
    throw new Error("JSON 文件体积超出安全限制");
  }
  return JSON.parse(str, (key, value) => (isForbiddenKey(key) ? undefined : value));
}

function assignSafeObjectKeys(target, source) {
  if (!source || typeof source !== "object" || Array.isArray(source)) return target;
  for (const [key, value] of Object.entries(source)) {
    if (isForbiddenKey(key)) continue;
    target[key] = value;
  }
  return target;
}

export const VALID_DIFFICULTIES = [
  "unrated",
  "introductory",
  "basic",
  "intermediate",
  "advanced",
  "challenge",
  "elite",
  "extreme",
];

const TEXT_DECODER = new TextDecoder("utf-8", { fatal: false });
const TEXT_ENCODER = new TextEncoder();

function decodeUtf8(bytes) {
  const str = TEXT_DECODER.decode(bytes);
  return str.charCodeAt(0) === 0xfeff ? str.slice(1) : str;
}

function normalizeNewlines(str) {
  return String(str ?? "").replace(/\r\n?/g, "\n");
}

export function naturalCompare(a, b) {
  const sa = String(a ?? "");
  const sb = String(b ?? "");
  const re = /(\d+|\D+)/g;
  const pa = sa.match(re) || [];
  const pb = sb.match(re) || [];
  const len = Math.min(pa.length, pb.length);
  for (let i = 0; i < len; i++) {
    const xa = pa[i];
    const xb = pb[i];
    if (xa === xb) continue;
    const da = /^\d+$/.test(xa);
    const db = /^\d+$/.test(xb);
    if (da && db) {
      const na = Number(xa);
      const nb = Number(xb);
      if (na !== nb) return na - nb;
      if (xa.length !== xb.length) return xa.length - xb.length;
    } else {
      const cmp = xa.toLowerCase().localeCompare(xb.toLowerCase());
      if (cmp !== 0) return cmp;
      if (xa !== xb) return xa < xb ? -1 : 1;
    }
  }
  return pa.length - pb.length;
}

export function slugifyProblemId(raw, fallback = "imported-problem") {
  const cleaned = String(raw ?? "")
    .trim()
    .replace(/\.[^.]+$/, "")
    .replace(/[^\w.-]+/g, "-")
    .replace(/^[-_.]+|[-_.]+$/g, "")
    .slice(0, 64);
  if (cleaned && /^[A-Za-z0-9]/.test(cleaned)) {
    return cleaned;
  }
  return fallback;
}

export function deduplicateProblemIds(items, existingIds = []) {
  const list = Array.isArray(items) ? items : [];
  const used = new Set(
    Array.from(existingIds || [], (id) => String(id ?? "").trim().toLowerCase()).filter(Boolean),
  );
  for (let i = 0; i < list.length; i++) {
    const item = list[i];
    if (!item || typeof item !== "object") continue;
    const base = slugifyProblemId(item.problem_id || item.title, `imported-${i + 1}`);
    let candidate = base;
    let seq = 2;
    while (used.has(candidate.toLowerCase())) {
      const suffix = `-${seq}`;
      candidate = `${base.slice(0, Math.max(1, 64 - suffix.length))}${suffix}`;
      seq++;
    }
    item.problem_id = candidate;
    used.add(candidate.toLowerCase());
  }
  return list;
}

export function normalizeDifficulty(raw) {
  const s = String(raw ?? "").trim().toLowerCase();
  if (!s) return "unrated";
  if (VALID_DIFFICULTIES.includes(s)) return s;
  const map = {
    "待评定": "unrated",
    "暂无评定": "unrated",
    "0": "unrated",
    "入门": "introductory",
    "入门级": "introductory",
    "easy": "introductory",
    "1": "introductory",
    "基础": "basic",
    "普及-": "basic",
    "2": "basic",
    "进阶": "intermediate",
    "普及": "intermediate",
    "普及/提高-": "intermediate",
    "medium": "intermediate",
    "3": "intermediate",
    "提高": "advanced",
    "普及+/提高": "advanced",
    "4": "advanced",
    "挑战": "challenge",
    "提高+/省选-": "challenge",
    "hard": "challenge",
    "5": "challenge",
    "竞赛精英": "elite",
    "省选": "elite",
    "省选/noi-": "elite",
    "6": "elite",
    "极难": "extreme",
    "noi": "extreme",
    "noi/noi+/ctsc": "extreme",
    "7": "extreme",
  };
  if (map[s]) return map[s];
  const n = Number(s);
  if (Number.isFinite(n)) {
    if (n <= 0) return "unrated";
    if (n <= 1) return "introductory";
    if (n <= 2) return "basic";
    if (n <= 4) return "intermediate";
    if (n <= 6) return "advanced";
    if (n <= 7) return "challenge";
    if (n <= 9) return "elite";
    return "extreme";
  }
  return "unrated";
}

export function normalizeReferenceLanguage(raw) {
  const s = String(raw ?? "").trim().toLowerCase();
  if (!s) return null;
  if (s === "python3" || s === "python" || s === "py" || s.startsWith("python") || s.startsWith("pypy")) {
    return "python3";
  }
  if (s === "cpp" || s === "c++" || s === "c" || s === "cc" || s === "cxx" || s.startsWith("c++") || s.startsWith("cpp") || s.startsWith("g++") || s.startsWith("gcc")) {
    return "cpp";
  }
  return null;
}

function parseTimeMs(raw, unitHint = "") {
  if (raw == null || raw === "") return null;
  const str = String(raw).trim().toLowerCase();
  const m = /^(\d+(?:\.\d+)?)\s*([a-z]*)$/.exec(str);
  if (!m) return null;
  const val = parseFloat(m[1]);
  if (!Number.isFinite(val) || val <= 0) return null;
  const unit = m[2] || String(unitHint || "").trim().toLowerCase();
  if (unit === "ms" || unit === "msec" || unit === "millisecond" || unit === "milliseconds") {
    return Math.round(val);
  }
  if (unit === "s" || unit === "sec" || unit === "second" || unit === "seconds") {
    return Math.round(val * 1000);
  }
  return val <= 30 ? Math.round(val * 1000) : Math.round(val);
}

function parseMemoryMib(raw, unitHint = "") {
  if (raw == null || raw === "") return null;
  const str = String(raw).trim().toLowerCase();
  const m = /^(\d+(?:\.\d+)?)\s*([a-z]*)$/.exec(str);
  if (!m) return null;
  const val = parseFloat(m[1]);
  if (!Number.isFinite(val) || val <= 0) return null;
  const unit = m[2] || String(unitHint || "").trim().toLowerCase();
  if (unit === "kb" || unit === "kib" || unit === "k") {
    return Math.max(16, Math.round(val / 1024));
  }
  if (unit === "gb" || unit === "gib" || unit === "g") {
    return Math.round(val * 1024);
  }
  if (unit === "b" || unit === "byte" || unit === "bytes") {
    return Math.max(16, Math.round(val / (1024 * 1024)));
  }
  return Math.round(val);
}

function normalizeLimits(rawTimeMs, rawMemoryMib, warnings, policy) {
  let time_ms = Number.isFinite(rawTimeMs) && rawTimeMs > 0 ? Math.round(rawTimeMs) : 1000;
  let memory_mib = Number.isFinite(rawMemoryMib) && rawMemoryMib > 0 ? Math.round(rawMemoryMib) : 256;
  if (time_ms < 50) {
    warnings.push(`时间限制 ${time_ms}ms 低于下限，已调整为 50ms`);
    time_ms = 50;
  } else if (time_ms > 10000) {
    warnings.push(`时间限制 ${time_ms}ms 超过上限，已调整为 10000ms`);
    time_ms = 10000;
  }
  if (memory_mib < 16) {
    warnings.push(`内存限制 ${memory_mib}MiB 低于下限，已调整为 16MiB`);
    memory_mib = 16;
  } else if (memory_mib > 512) {
    warnings.push(`内存限制 ${memory_mib}MiB 超过上限，已调整为 512MiB`);
    memory_mib = 512;
  }
  if (policy != null && policy !== "uniform" && policy !== "language_v1") {
    throw new Error("不支持的语言时限策略");
  }
  return { time_ms, memory_mib, ...(policy && { time_policy: policy }) };
}

export function distributeBasisPoints(caseCounts, weights = null) {
  const counts = (Array.isArray(caseCounts) ? caseCounts : [])
    .map((n) => Math.max(0, Math.floor(Number(n) || 0)))
    .filter((n) => n > 0);
  if (counts.length === 0) return [];

  const totalCases = counts.reduce((acc, n) => acc + n, 0);
  const rawWeights =
    Array.isArray(weights) && weights.length === counts.length
      ? weights.map((w, idx) => (Number(w) > 0 ? Number(w) : counts[idx]))
      : counts.slice();
  const weightSum = rawWeights.reduce((acc, w) => acc + w, 0) || totalCases;

  const scores = rawWeights.map((w) => Math.max(1, Math.floor((w / weightSum) * 10000)));
  let diff = 10000 - scores.reduce((acc, s) => acc + s, 0);

  if (diff > 0) {
    const order = rawWeights
      .map((w, idx) => ({
        idx,
        frac: (w / weightSum) * 10000 - Math.floor((w / weightSum) * 10000),
      }))
      .sort((a, b) => b.frac - a.frac || b.idx - a.idx);
    let p = 0;
    while (diff > 0) {
      scores[order[p % order.length].idx] += 1;
      diff--;
      p++;
    }
  } else if (diff < 0) {
    const order = scores
      .map((s, idx) => ({ idx, s }))
      .sort((a, b) => b.s - a.s);
    let p = 0;
    while (diff < 0 && p < 20000) {
      const target = order[p % order.length].idx;
      if (scores[target] > 1) {
        scores[target] -= 1;
        diff++;
      }
      p++;
    }
  }

  return counts.map((case_count, idx) => ({
    case_count,
    score_basis_points: scores[idx],
  }));
}

function normalizeSubtasks(rawSubtasks, hiddenCount) {
  if (hiddenCount <= 0) return [];
  if (Array.isArray(rawSubtasks) && rawSubtasks.length > 0) {
    const valid = rawSubtasks
      .map((st) => ({
        case_count: Math.floor(Number(st?.case_count ?? st?.cases ?? 0)),
        score_basis_points: Math.floor(Number(st?.score_basis_points ?? st?.score ?? 0)),
      }))
      .filter((st) => st.case_count > 0);
    const sumCases = valid.reduce((acc, st) => acc + st.case_count, 0);
    const sumBp = valid.reduce((acc, st) => acc + st.score_basis_points, 0);
    if (sumCases === hiddenCount && sumBp === 10000 && valid.every((st) => st.score_basis_points >= 1)) {
      return valid;
    }
    if (sumCases === hiddenCount) {
      return distributeBasisPoints(
        valid.map((st) => st.case_count),
        valid.map((st) => (st.score_basis_points > 0 ? st.score_basis_points : st.case_count)),
      );
    }
  }
  return [{ case_count: hiddenCount, score_basis_points: 10000 }];
}

function computeDraftByteSize(payload) {
  return TEXT_ENCODER.encode(JSON.stringify(payload)).byteLength;
}

export function buildDraftPayload(item) {
  const warnings = [];
  const title = String(item?.title ?? "").trim() || "未命名题目";
  const statement = normalizeNewlines(item?.statement ?? "").trim() || title;
  const difficulty = normalizeDifficulty(item?.difficulty);
  const tags = Array.from(
    new Set(
      (Array.isArray(item?.tags) ? item.tags : [])
        .map((t) => String(t ?? "").trim())
        .filter(Boolean),
    ),
  );
  const samples = (Array.isArray(item?.samples) ? item.samples : []).map((s, idx) => ({
    id: String(s?.id ?? `sample-${idx + 1}`).trim() || `sample-${idx + 1}`,
    input: normalizeNewlines(s?.input ?? ""),
    expected: normalizeNewlines(s?.expected ?? s?.output ?? ""),
  }));
  const hidden_cases = (Array.isArray(item?.hidden_cases) ? item.hidden_cases : [])
    .slice(0, MAX_HIDDEN_CASES)
    .map((c) => ({
      input: normalizeNewlines(c?.input ?? ""),
      expected: normalizeNewlines(c?.expected ?? c?.output ?? ""),
    }));
  const limits = normalizeLimits(
    item?.limits?.time_ms ?? item?.timeLimitMs,
    item?.limits?.memory_mib ?? item?.memoryLimitMb,
    warnings,
    item?.limits?.time_policy,
  );
  const subtasks = normalizeSubtasks(item?.subtasks, hidden_cases.length);

  return {
    title,
    statement,
    difficulty,
    tags,
    samples,
    hidden_cases,
    limits,
    subtasks,
  };
}

function finalizeImportItem(raw) {
  const warnings = Array.isArray(raw.warnings) ? [...raw.warnings] : [];
  const orphans = Array.isArray(raw.orphans) ? [...raw.orphans] : [];
  const rawHidden = Array.isArray(raw.hidden_cases) ? raw.hidden_cases : [];
  if (rawHidden.length > MAX_HIDDEN_CASES) {
    warnings.push(`隐藏测试点共 ${rawHidden.length} 组，超过上限 ${MAX_HIDDEN_CASES}，已截断`);
  }
  const limits = normalizeLimits(
    raw.limits?.time_ms ?? raw.timeLimitMs,
    raw.limits?.memory_mib ?? raw.memoryLimitMb,
    warnings,
    raw.limits?.time_policy,
  );
  const rawRefs = Array.isArray(raw.references) ? raw.references : [];
  const references = [];
  for (const r of rawRefs) {
    const lang = normalizeReferenceLanguage(r?.language);
    const source = normalizeNewlines(r?.source ?? "").trim();
    if (!lang || !source) continue;
    if (references.length >= MAX_REFERENCE_SOLUTIONS) {
      warnings.push(`参考解超过 ${MAX_REFERENCE_SOLUTIONS} 份上限，仅保留前 ${MAX_REFERENCE_SOLUTIONS} 份`);
      break;
    }
    references.push({ language: lang, source: `${source}\n` });
  }

  const item = {
    problem_id: slugifyProblemId(raw.problem_id || raw.pid || raw.id || raw.title, raw.fallbackId || "imported-1"),
    revision: String(raw.revision || "v1").trim() || "v1",
    title: String(raw.title || "").trim() || "未命名题目",
    statement: normalizeNewlines(raw.statement || "").trim() || String(raw.title || "未命名题目").trim(),
    difficulty: normalizeDifficulty(raw.difficulty),
    tags: Array.from(
      new Set((Array.isArray(raw.tags) ? raw.tags : []).map((t) => String(t ?? "").trim()).filter(Boolean)),
    ),
    limits,
    samples: (Array.isArray(raw.samples) ? raw.samples : []).map((s, idx) => ({
      id: String(s?.id || `sample-${idx + 1}`).trim() || `sample-${idx + 1}`,
      input: normalizeNewlines(s?.input ?? ""),
      expected: normalizeNewlines(s?.expected ?? s?.output ?? ""),
    })),
    hidden_cases: rawHidden.slice(0, MAX_HIDDEN_CASES).map((c) => ({
      input: normalizeNewlines(c?.input ?? ""),
      expected: normalizeNewlines(c?.expected ?? c?.output ?? ""),
    })),
    subtasks: normalizeSubtasks(raw.subtasks, Math.min(rawHidden.length, MAX_HIDDEN_CASES)),
    judgeMode: raw.judgeMode === "checker" || raw.judgeMode === "interactive" ? raw.judgeMode : "text",
    checkerSource: raw.checkerSource ? normalizeNewlines(raw.checkerSource) : null,
    interactorSource: raw.interactorSource ? normalizeNewlines(raw.interactorSource) : null,
    references,
    orphans,
    warnings,
    sourceFormat: raw.sourceFormat || "json",
    sourceFile: raw.sourceFile || "",
    isTestdataOnly: Boolean(raw.isTestdataOnly),
    sizeBytes: 0,
    oversize: false,
  };

  const payload = buildDraftPayload(item);
  item.sizeBytes = computeDraftByteSize(payload);
  item.oversize = item.sizeBytes > MAX_DRAFT_PACKAGE_BYTES;
  if (item.oversize) {
    const mib = (item.sizeBytes / (1024 * 1024)).toFixed(2);
    item.warnings.push(`题目包体积 ${mib} MiB 超过 128 MiB 限制，请精简测试数据后再提交`);
  }
  return item;
}

// ─── 1. Pure Browser ZIP Reader (Method 0 Stored + Method 8 Deflate) ──────────

async function inflateRawBytes(compressed, { maxBytes = MAX_ZIP_ENTRY_BYTES, compressedSize = compressed.byteLength } = {}) {
  const limit = Math.max(0, Math.min(maxBytes, MAX_ZIP_ENTRY_BYTES));
  const compLen = Math.max(0, Number(compressedSize) || compressed.byteLength);

  const checkRatio = (total) => {
    if (total > limit) {
      throw new Error(`ZIP 条目解压体积超过安全限制（上限 ${Math.round(MAX_ZIP_ENTRY_BYTES / (1024 * 1024))} MiB，疑似压缩炸弹）`);
    }
    if (total > MAX_ZIP_RATIO_CHECK_THRESHOLD && (compLen === 0 || total / compLen > MAX_ZIP_COMPRESSION_RATIO)) {
      throw new Error(`ZIP 条目压缩比超过安全限制（>${MAX_ZIP_COMPRESSION_RATIO}x，疑似压缩炸弹）`);
    }
  };

  if (typeof DecompressionStream === "function") {
    try {
      const ds = new DecompressionStream("deflate-raw");
      const writer = ds.writable.getWriter();
      const reader = ds.readable.getReader();
      const chunks = [];
      let total = 0;
      let limitError = null;

      const readAll = (async () => {
        while (true) {
          const { value, done } = await reader.read();
          if (done) break;
          if (value && value.byteLength > 0) {
            total += value.byteLength;
            try {
              checkRatio(total);
            } catch (err) {
              limitError = err;
              reader.cancel(err).catch(() => {});
              writer.abort(err).catch(() => {});
              throw err;
            }
            chunks.push(value);
          }
        }
      })();

      const writeAll = (async () => {
        try {
          await writer.write(compressed);
          await writer.close();
        } catch (err) {
          if (!limitError) throw err;
        }
      })();

      await Promise.all([readAll, writeAll]);
      if (limitError) throw limitError;

      const out = new Uint8Array(total);
      let offset = 0;
      for (const chunk of chunks) {
        out.set(chunk, offset);
        offset += chunk.byteLength;
      }
      return out;
    } catch (err) {
      if (err && /安全限制|压缩炸弹/.test(String(err.message || ""))) {
        throw err;
      }
      if (!globalThis.process?.versions?.node) {
        throw err;
      }
    }
  }

  // Node unit-test fallback
  if (globalThis.process?.versions?.node) {
    const zlib = await import("node:zlib");
    let buf;
    try {
      buf = zlib.inflateRawSync(compressed, { maxOutputLength: limit });
    } catch (err) {
      if (err && (err.code === "ERR_BUFFER_TOO_LARGE" || err instanceof RangeError)) {
        throw new Error(`ZIP 条目解压体积超过安全限制（上限 ${Math.round(MAX_ZIP_ENTRY_BYTES / (1024 * 1024))} MiB，疑似压缩炸弹）`);
      }
      throw err;
    }
    checkRatio(buf.byteLength);
    return new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
  }

  throw new Error("当前浏览器不支持 DecompressionStream('deflate-raw')，无法解压 ZIP 文件");
}

export function validateZipEntryPath(rawEntryName) {
  const decoded = String(rawEntryName ?? "");
  if (!decoded) return "";
  if (decoded.includes("\0") || /[\x00-\x1f\x7f]/.test(decoded)) {
    throw new Error("ZIP 条目路径包含非法控制字符或空字节，已拒绝解压");
  }
  const normalized = decoded.replace(/\\/g, "/");
  if (/^[A-Za-z]:/.test(normalized) || normalized.startsWith("/")) {
    throw new Error(`ZIP 条目包含非法绝对路径：${decoded}`);
  }
  const stripped = normalized.replace(/^(\.\/)+/, "");
  const segments = stripped.split("/");
  for (const seg of segments) {
    if (seg === "..") {
      throw new Error(`ZIP 条目包含路径穿越片段 (..)：${decoded}`);
    }
  }
  return stripped;
}

function isJunkZipPath(path) {
  if (!path || path.endsWith("/")) return true;
  const parts = path.split("/");
  if (parts.some((p) => p === "__MACOSX" || p === ".DS_Store" || p === "Thumbs.db")) {
    return true;
  }
  const base = parts[parts.length - 1];
  if (base.startsWith("._")) return true;
  return false;
}

function parseZip64Extra(view, start, extraLen, uSize, cSize, localOffset) {
  let pos = start;
  const end = start + extraLen;
  let uncomp = uSize;
  let comp = cSize;
  let offset = localOffset;
  while (pos + 4 <= end) {
    const headerId = view.getUint16(pos, true);
    const dataSize = view.getUint16(pos + 2, true);
    pos += 4;
    if (headerId === 0x0001) {
      let cur = pos;
      if (uncomp === 0xffffffff && cur + 8 <= pos + dataSize) {
        uncomp = Number(view.getBigUint64(cur, true));
        cur += 8;
      }
      if (comp === 0xffffffff && cur + 8 <= pos + dataSize) {
        comp = Number(view.getBigUint64(cur, true));
        cur += 8;
      }
      if (offset === 0xffffffff && cur + 8 <= pos + dataSize) {
        offset = Number(view.getBigUint64(cur, true));
      }
      break;
    }
    pos += dataSize;
  }
  return { uncomp, comp, offset };
}

export async function parseZipBuffer(arrayBuffer) {
  const bytes =
    arrayBuffer instanceof Uint8Array
      ? arrayBuffer
      : new Uint8Array(arrayBuffer);
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const len = bytes.byteLength;

  if (len < 22) {
    throw new Error("无效的 ZIP 文件（文件过小）");
  }
  if (len > MAX_ZIP_FILE_BYTES) {
    throw new Error(`ZIP 文件体积超过上限（${Math.round(MAX_ZIP_FILE_BYTES / (1024 * 1024))} MiB）`);
  }

  const minEocdPos = Math.max(0, len - 65557);
  let eocdPos = -1;
  for (let i = len - 22; i >= minEocdPos; i--) {
    if (view.getUint32(i, true) === 0x06054b50) {
      const commentLen = view.getUint16(i + 20, true);
      if (i + 22 + commentLen === len) {
        eocdPos = i;
        break;
      }
    }
  }
  if (eocdPos === -1) {
    throw new Error("无效的 ZIP 文件（未找到中央目录结束标记 EOCD）");
  }

  const cdCount = view.getUint16(eocdPos + 10, true);
  if (cdCount > MAX_ZIP_ENTRIES) {
    throw new Error(`ZIP 条目数 (${cdCount}) 超过安全上限 (${MAX_ZIP_ENTRIES})`);
  }
  const cdSize = view.getUint32(eocdPos + 12, true);
  const cdOffset = view.getUint32(eocdPos + 16, true);
  if (cdOffset + cdSize > len) {
    throw new Error("ZIP 中央目录偏移越界，文件可能已损坏");
  }

  const entries = [];
  let pos = cdOffset;
  const cdEnd = cdOffset + cdSize;
  let totalDecompressed = 0;

  for (let idx = 0; idx < cdCount && pos + 46 <= cdEnd; idx++) {
    const sig = view.getUint32(pos, true);
    if (sig !== 0x02014b50) {
      throw new Error(`ZIP 中央目录条目 #${idx} 签名无效`);
    }
    const method = view.getUint16(pos + 10, true);
    let compSize = view.getUint32(pos + 20, true);
    let uncompSize = view.getUint32(pos + 24, true);
    const nameLen = view.getUint16(pos + 28, true);
    const extraLen = view.getUint16(pos + 30, true);
    const commentLen = view.getUint16(pos + 32, true);
    let localHeaderOffset = view.getUint32(pos + 42, true);

    if (pos + 46 + nameLen + extraLen + commentLen > cdEnd) {
      throw new Error(`ZIP 中央目录条目 #${idx} 长度越界`);
    }

    const nameBytes = bytes.subarray(pos + 46, pos + 46 + nameLen);
    const rawName = validateZipEntryPath(decodeUtf8(nameBytes));

    if (compSize === 0xffffffff || uncompSize === 0xffffffff || localHeaderOffset === 0xffffffff) {
      const z64 = parseZip64Extra(view, pos + 46 + nameLen, extraLen, uncompSize, compSize, localHeaderOffset);
      uncompSize = z64.uncomp;
      compSize = z64.comp;
      localHeaderOffset = z64.offset;
    }

    pos += 46 + nameLen + extraLen + commentLen;

    if (isJunkZipPath(rawName)) continue;

    if (
      !Number.isSafeInteger(compSize) ||
      !Number.isSafeInteger(uncompSize) ||
      !Number.isSafeInteger(localHeaderOffset) ||
      compSize < 0 ||
      uncompSize < 0 ||
      localHeaderOffset < 0
    ) {
      throw new Error(`ZIP 条目头部大小字段非法：${rawName}`);
    }

    if (uncompSize > MAX_ZIP_ENTRY_BYTES || totalDecompressed + uncompSize > MAX_ZIP_TOTAL_BYTES) {
      throw new Error(`ZIP 解压总体积超过安全限制（疑似压缩炸弹）：${rawName}`);
    }
    if (
      uncompSize > MAX_ZIP_RATIO_CHECK_THRESHOLD &&
      (compSize === 0 || uncompSize / compSize > MAX_ZIP_COMPRESSION_RATIO)
    ) {
      throw new Error(`ZIP 条目声明压缩比异常（>${MAX_ZIP_COMPRESSION_RATIO}x，疑似压缩炸弹）：${rawName}`);
    }

    if (localHeaderOffset + 30 > len || view.getUint32(localHeaderOffset, true) !== 0x04034b50) {
      throw new Error(`ZIP 本地文件头损坏：${rawName}`);
    }

    const lNameLen = view.getUint16(localHeaderOffset + 26, true);
    const lExtraLen = view.getUint16(localHeaderOffset + 28, true);
    const dataStart = localHeaderOffset + 30 + lNameLen + lExtraLen;
    const dataEnd = dataStart + compSize;
    if (dataStart < 0 || dataEnd < dataStart || dataEnd > len) {
      throw new Error(`ZIP 条目数据越界：${rawName}`);
    }

    const remainingBudget = MAX_ZIP_TOTAL_BYTES - totalDecompressed;
    const entryBudget = Math.min(MAX_ZIP_ENTRY_BYTES, remainingBudget);
    const compressed = bytes.subarray(dataStart, dataEnd);
    let fileBytes;
    if (method === 0) {
      if (compressed.byteLength > entryBudget) {
        throw new Error(`ZIP 解压总体积超过安全限制：${rawName}`);
      }
      fileBytes = new Uint8Array(compressed);
    } else if (method === 8) {
      fileBytes = await inflateRawBytes(compressed, { maxBytes: entryBudget, compressedSize: compSize });
    } else {
      throw new Error(`ZIP 条目 ${rawName} 使用了不支持的压缩算法 (method=${method})`);
    }

    totalDecompressed += fileBytes.byteLength;
    if (totalDecompressed > MAX_ZIP_TOTAL_BYTES) {
      throw new Error(`ZIP 解压总体积超过安全限制（上限 ${Math.round(MAX_ZIP_TOTAL_BYTES / (1024 * 1024))} MiB）`);
    }

    let cachedText = null;
    entries.push({
      path: rawName,
      bytes: fileBytes,
      text() {
        if (cachedText === null) cachedText = decodeUtf8(fileBytes);
        return cachedText;
      },
    });
  }

  return entries;
}

// ─── 2. Smart Testcase Pairing ────────────────────────────────────────────────

function readEntryText(entry) {
  if (typeof entry?.text === "function") return normalizeNewlines(entry.text());
  if (typeof entry?.content === "string") return normalizeNewlines(entry.content);
  if (entry?.bytes instanceof Uint8Array) return normalizeNewlines(decodeUtf8(entry.bytes));
  return "";
}

function classifyTestCasePath(rawPath) {
  const normalized = String(rawPath ?? "").replace(/\\/g, "/").replace(/^\.?\//, "");
  const slashIdx = normalized.lastIndexOf("/");
  let dir = slashIdx === -1 ? "" : normalized.slice(0, slashIdx);
  const fileName = slashIdx === -1 ? normalized : normalized.slice(slashIdx + 1);
  const lowerFile = fileName.toLowerCase();

  let role = null; // "in" | "out"
  let stem = null;

  // Compound extensions like 1.in.txt / 1.out.txt / 1.ans.txt
  let m = /^(.+?)\.(in|inp|input)\.txt$/i.exec(fileName);
  if (m) {
    role = "in";
    stem = m[1];
  } else if ((m = /^(.+?)\.(out|ans|sol|output)\.txt$/i.exec(fileName))) {
    role = "out";
    stem = m[1];
  } else if ((m = /^(.+?)\.(in|inp|input)$/i.exec(fileName))) {
    role = "in";
    stem = m[1];
  } else if ((m = /^(.+?)\.(out|ans|sol|output)$/i.exec(fileName))) {
    role = "out";
    stem = m[1];
  } else if (lowerFile.endsWith(".txt")) {
    const baseNoExt = fileName.slice(0, -4);
    if ((m = /^(?:input|in)[_-]?(\d+.*)$/i.exec(baseNoExt))) {
      role = "in";
      stem = m[1];
    } else if ((m = /^(?:output|answer|out|ans)[_-]?(\d+.*)$/i.exec(baseNoExt))) {
      role = "out";
      stem = m[1];
    } else if ((m = /^(.+?)[_-](?:input|in)$/i.exec(baseNoExt))) {
      role = "in";
      stem = m[1];
    } else if ((m = /^(.+?)[_-](?:output|answer|out|ans)$/i.exec(baseNoExt))) {
      role = "out";
      stem = m[1];
    } else {
      const dirParts = dir.split("/").filter(Boolean);
      const lastDir = (dirParts[dirParts.length - 1] || "").toLowerCase();
      if (lastDir === "in" || lastDir === "input" || lastDir === "inputs") {
        role = "in";
        stem = baseNoExt;
      } else if (lastDir === "out" || lastDir === "output" || lastDir === "outputs" || lastDir === "ans" || lastDir === "answers") {
        role = "out";
        stem = baseNoExt;
      }
    }
  }

  if (!role || !stem) return null;

  // Collapse sibling input/output directories so input/1.in matches output/1.out
  const dirParts = dir.split("/").filter(Boolean);
  const lastDir = (dirParts[dirParts.length - 1] || "").toLowerCase();
  if (
    (role === "in" && (lastDir === "in" || lastDir === "input" || lastDir === "inputs")) ||
    (role === "out" && (lastDir === "out" || lastDir === "output" || lastDir === "outputs" || lastDir === "ans" || lastDir === "answers"))
  ) {
    dir = dirParts.slice(0, -1).join("/");
  }

  const lowerStem = stem.toLowerCase();
  const lowerDir = dir.toLowerCase();
  const isSample =
    /(^|\/)(samples?|examples?)(\/|$)/i.test(lowerDir) ||
    /^(sample|example)[_-]?\d*/i.test(lowerStem);

  const subMatch =
    /(?:^|\/)(?:subtask|sub|group)[_-]?(\d+)(?:\/|$)/i.exec(lowerDir) ||
    /^(?:subtask|sub|group)[_-]?(\d+)(?:[_-]|$)/i.exec(lowerStem);
  const subtaskKey = subMatch ? `subtask-${Number(subMatch[1])}` : null;

  return {
    path: normalized,
    dir,
    stem,
    key: `${dir.toLowerCase()}::${lowerStem}`,
    role,
    isSample,
    subtaskKey,
    priority: lowerFile.endsWith(".out") ? 2 : lowerFile.endsWith(".ans") ? 1 : 0,
  };
}

export function pairTestCaseFiles(entries) {
  const list = Array.isArray(entries) ? entries : [];
  const buckets = new Map();

  for (const entry of list) {
    const info = classifyTestCasePath(entry?.path || entry?.name || "");
    if (!info) continue;
    let bucket = buckets.get(info.key);
    if (!bucket) {
      bucket = {
        key: info.key,
        dir: info.dir,
        stem: info.stem,
        isSample: info.isSample,
        subtaskKey: info.subtaskKey,
        inEntry: null,
        outEntry: null,
        outPriority: -1,
      };
      buckets.set(info.key, bucket);
    }
    if (info.isSample) bucket.isSample = true;
    if (info.subtaskKey && !bucket.subtaskKey) bucket.subtaskKey = info.subtaskKey;

    if (info.role === "in") {
      if (!bucket.inEntry) bucket.inEntry = { entry, path: info.path };
    } else {
      if (!bucket.outEntry || info.priority > bucket.outPriority) {
        bucket.outEntry = { entry, path: info.path };
        bucket.outPriority = info.priority;
      }
    }
  }

  const sorted = Array.from(buckets.values()).sort(
    (a, b) => naturalCompare(a.dir, b.dir) || naturalCompare(a.stem, b.stem),
  );

  const samples = [];
  const hiddenWithSubtask = [];
  const orphans = [];
  const warnings = [];

  for (const b of sorted) {
    if (b.inEntry && b.outEntry) {
      const input = readEntryText(b.inEntry.entry);
      const expected = readEntryText(b.outEntry.entry);
      if (b.isSample) {
        samples.push({
          id: `sample-${samples.length + 1}`,
          input,
          expected,
        });
      } else {
        hiddenWithSubtask.push({
          subtaskKey: b.subtaskKey,
          input,
          expected,
        });
      }
    } else if (b.inEntry) {
      orphans.push(b.inEntry.path);
    } else if (b.outEntry) {
      orphans.push(b.outEntry.path);
    }
  }

  if (orphans.length > 0) {
    const preview = orphans.slice(0, 6).join("、");
    const suffix = orphans.length > 6 ? ` 等 ${orphans.length} 个文件` : "";
    warnings.push(`存在 ${orphans.length} 个未配对的测试文件：${preview}${suffix}`);
  }

  const cappedHidden = hiddenWithSubtask.slice(0, MAX_HIDDEN_CASES);
  if (hiddenWithSubtask.length > MAX_HIDDEN_CASES) {
    warnings.push(`隐藏测试点共 ${hiddenWithSubtask.length} 组，超过上限 ${MAX_HIDDEN_CASES}，已截断`);
  }

  const hidden_cases = cappedHidden.map(({ input, expected }) => ({ input, expected }));

  let subtasks = [];
  if (cappedHidden.length > 0) {
    const hasSubtaskTags = cappedHidden.some((c) => c.subtaskKey !== null);
    if (hasSubtaskTags) {
      const groups = [];
      for (const c of cappedHidden) {
        const key = c.subtaskKey || "subtask-default";
        if (groups.length === 0 || groups[groups.length - 1].key !== key) {
          groups.push({ key, count: 1 });
        } else {
          groups[groups.length - 1].count += 1;
        }
      }
      subtasks = distributeBasisPoints(groups.map((g) => g.count));
    } else {
      subtasks = [{ case_count: cappedHidden.length, score_basis_points: 10000 }];
    }
  }

  return { samples, hidden_cases, subtasks, orphans, warnings };
}

// ─── 3. Lightweight Zero-Dependency YAML Parser (Hydro / NOI / UOJ) ──────────

function parseYamlScalar(raw) {
  const s = String(raw ?? "").trim();
  if (!s) return "";
  if ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'"))) {
    return s.slice(1, -1).replace(/\\n/g, "\n").replace(/\\"/g, '"').replace(/\\'/g, "'");
  }
  if (s === "true") return true;
  if (s === "false") return false;
  if (s === "null" || s === "~") return null;
  if (/^-?\d+(?:\.\d+)?$/.test(s)) return Number(s);
  return s;
}

function stripYamlInlineComment(line) {
  let inSingle = false;
  let inDouble = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (ch === "'" && !inDouble) inSingle = !inSingle;
    else if (ch === '"' && !inSingle && line[i - 1] !== "\\") inDouble = !inDouble;
    else if (ch === "#" && !inSingle && !inDouble && (i === 0 || /\s/.test(line[i - 1]))) {
      return line.slice(0, i).trimEnd();
    }
  }
  return line;
}

function parseSimpleYaml(yamlText) {
  const src = normalizeNewlines(yamlText);
  if (src.length > MAX_IMPORT_TEXT_BYTES) {
    throw new Error("YAML 配置文件体积超出安全限制");
  }
  const lines = src.split("\n");
  const result = Object.create(null);
  let currentKey = null;
  let currentSubtask = null;

  for (let i = 0; i < lines.length; i++) {
    const cleaned = stripYamlInlineComment(lines[i]);
    if (!cleaned.trim() || cleaned.trim() === "---") continue;

    const indent = cleaned.length - cleaned.trimStart().length;
    const trimmed = cleaned.trim();

    if (indent === 0) {
      currentSubtask = null;
      const kv = /^([A-Za-z0-9_-]+)\s*:\s*(.*)$/.exec(trimmed);
      if (!kv) {
        currentKey = null;
        continue;
      }
      const key = kv[1];
      if (isForbiddenKey(key)) {
        currentKey = null;
        continue;
      }
      const val = kv[2].trim();
      currentKey = key;

      if (val === "") {
        result[key] = [];
      } else if (val.startsWith("[") && val.endsWith("]")) {
        const inner = val.slice(1, -1).trim();
        result[key] = inner
          ? inner.split(",").map((part) => parseYamlScalar(part)).filter((x) => x !== "")
          : [];
        currentKey = null;
      } else {
        result[key] = parseYamlScalar(val);
        currentKey = null;
      }
      continue;
    }

    // Indented line inside a top-level list or map
    if (currentKey && !isForbiddenKey(currentKey)) {
      if (trimmed.startsWith("-")) {
        if (!Array.isArray(result[currentKey])) result[currentKey] = [];
        const rest = trimmed.slice(1).trim();
        const itemKv = /^([A-Za-z0-9_-]+)\s*:\s*(.*)$/.exec(rest);
        if (itemKv) {
          currentSubtask = Object.create(null);
          if (!isForbiddenKey(itemKv[1])) {
            currentSubtask[itemKv[1]] = parseYamlScalar(itemKv[2]);
          }
          result[currentKey].push(currentSubtask);
        } else if (rest) {
          currentSubtask = null;
          result[currentKey].push(parseYamlScalar(rest));
        } else {
          currentSubtask = Object.create(null);
          result[currentKey].push(currentSubtask);
        }
      } else if (currentSubtask && typeof currentSubtask === "object") {
        const subKv = /^([A-Za-z0-9_-]+)\s*:\s*(.*)$/.exec(trimmed);
        if (subKv && !isForbiddenKey(subKv[1])) {
          const val = subKv[2].trim();
          if (val.startsWith("[") && val.endsWith("]")) {
            const inner = val.slice(1, -1).trim();
            currentSubtask[subKv[1]] = inner
              ? inner.split(",").map((part) => parseYamlScalar(part)).filter((x) => x !== "")
              : [];
          } else {
            currentSubtask[subKv[1]] = parseYamlScalar(val);
          }
        }
      } else {
        const nestedKv = /^([A-Za-z0-9_-]+)\s*:\s*(.*)$/.exec(trimmed);
        if (nestedKv && !isForbiddenKey(nestedKv[1])) {
          if (Array.isArray(result[currentKey]) && result[currentKey].length === 0) {
            result[currentKey] = Object.create(null);
          }
          if (result[currentKey] && typeof result[currentKey] === "object" && !Array.isArray(result[currentKey])) {
            result[currentKey][nestedKv[1]] = parseYamlScalar(nestedKv[2]);
          }
        }
      }
    }
  }

  return result;
}

function parseUojProblemConf(confText) {
  const out = Object.create(null);
  for (const rawLine of normalizeNewlines(confText).split("\n")) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const parts = line.split(/\s+/);
    if (parts.length >= 2 && !isForbiddenKey(parts[0])) {
      out[parts[0]] = parts.slice(1).join(" ");
    }
  }
  return out;
}

// ─── 4. Markdown Problem Parser ───────────────────────────────────────────────

function extractSamplesFromMarkdown(mdText) {
  const text = normalizeNewlines(mdText);
  const samples = [];

  // Strategy A: Fenced code blocks after 样例输入 / Sample Input and 样例输出 / Sample Output headings
  const headingFenceRe =
    /(?:^|\n)#{1,6}[ \t]*(?:样例输入|输入样例|Sample[ \t]*Input)[ \t]*(\d*)[ \t]*\n+```[^\n]*\n([\s\S]*?)```[ \t]*\n+#{1,6}[ \t]*(?:样例输出|输出样例|Sample[ \t]*Output)[ \t]*\1?[ \t]*\n+```[^\n]*\n([\s\S]*?)```/gi;
  let m;
  while ((m = headingFenceRe.exec(text)) !== null) {
    samples.push({
      id: `sample-${samples.length + 1}`,
      input: m[2].replace(/\n$/, ""),
      expected: m[3].replace(/\n$/, ""),
    });
  }
  if (samples.length > 0) return samples;

  // Strategy B: Hydro fenced blocks ```input1 ... ``` / ```output1 ... ```
  const hydroInRe = /```input(\d*)\n([\s\S]*?)```/gi;
  const hydroOutMap = new Map();
  const hydroOutRe = /```output(\d*)\n([\s\S]*?)```/gi;
  while ((m = hydroOutRe.exec(text)) !== null) {
    hydroOutMap.set(m[1] || "1", m[2].replace(/\n$/, ""));
  }
  while ((m = hydroInRe.exec(text)) !== null) {
    const idx = m[1] || "1";
    if (hydroOutMap.has(idx)) {
      samples.push({
        id: `sample-${samples.length + 1}`,
        input: m[2].replace(/\n$/, ""),
        expected: hydroOutMap.get(idx),
      });
    }
  }
  if (samples.length > 0) return samples;

  // Strategy C: Plain label lines ("样例输入：" ... "样例输出：" ...)
  const plainRe =
    /(?:^|\n)(?:\*\*|#{1,6}[ \t]*)?(?:样例输入|输入样例|Sample[ \t]*Input)[ \t]*(\d*)[：:]?\*?\*?[ \t]*\n+([\s\S]*?)\n+(?:\*\*|#{1,6}[ \t]*)?(?:样例输出|输出样例|Sample[ \t]*Output)[ \t]*\1?[：:]?\*?\*?[ \t]*\n+([\s\S]*?)(?=\n+(?:\*\*|#{1,6}[ \t]*)?(?:样例输入|输入样例|Sample[ \t]*Input|数据范围|提示|说明|Hint)|$)/gi;
  while ((m = plainRe.exec(text)) !== null) {
    const inp = m[2].replace(/^```[^\n]*\n?|```$/g, "").trim();
    const out = m[3].replace(/^```[^\n]*\n?|```$/g, "").trim();
    if (inp || out) {
      samples.push({
        id: `sample-${samples.length + 1}`,
        input: inp,
        expected: out,
      });
    }
  }

  return samples;
}

export function parseMarkdownProblem(mdText, fallbackTitle = "未命名题目") {
  const rawNormalized = normalizeNewlines(mdText);
  if (rawNormalized.length > MAX_IMPORT_TEXT_BYTES) {
    throw new Error(`Markdown 文件体积超过安全限制（上限 ${Math.round(MAX_IMPORT_TEXT_BYTES / (1024 * 1024))} MiB）`);
  }
  let text = rawNormalized.trim();
  let frontmatter = Object.create(null);

  if (text.startsWith("---\n")) {
    const endIdx = text.indexOf("\n---", 4);
    if (endIdx !== -1) {
      frontmatter = parseSimpleYaml(text.slice(4, endIdx));
      text = text.slice(endIdx + 4).trim();
    }
  }

  let title = String(frontmatter.title || "").trim();
  const h1Match = /^#\s+(.+?)\s*(?:\n|$)/.exec(text);
  if (h1Match) {
    if (!title) title = h1Match[1].trim();
    text = text.slice(h1Match[0].length).trim();
  }
  if (!title) title = String(fallbackTitle || "未命名题目").trim() || "未命名题目";

  let pid = frontmatter.pid || frontmatter.id || frontmatter.problem_id || "";
  let difficulty = frontmatter.difficulty || "";
  let tags = Array.isArray(frontmatter.tags || frontmatter.tag)
    ? frontmatter.tags || frontmatter.tag
    : [];
  let timeMs = parseTimeMs(frontmatter.time_limit ?? frontmatter.time);
  let memMib = parseMemoryMib(frontmatter.memory_limit ?? frontmatter.memory);

  const bodyLines = [];
  const lines = text.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const trimmed = line.trim();
    let m;
    if (i < 12 && (m = /^(?:题号|题目编号|PID|ID)\s*[：:]\s*(.+)$/i.exec(trimmed))) {
      if (!pid) pid = m[1].trim();
      continue;
    }
    if (i < 12 && (m = /^(?:时间限制|Time\s*Limit)\s*[：:]\s*(.+)$/i.exec(trimmed))) {
      if (!timeMs) timeMs = parseTimeMs(m[1]);
      continue;
    }
    if (i < 12 && (m = /^(?:内存限制|空间限制|Memory\s*Limit)\s*[：:]\s*(.+)$/i.exec(trimmed))) {
      if (!memMib) memMib = parseMemoryMib(m[1]);
      continue;
    }
    if (i < 12 && (m = /^(?:难度|Difficulty)\s*[：:]\s*(.+)$/i.exec(trimmed))) {
      if (!difficulty) difficulty = m[1].trim();
      continue;
    }
    if (i < 12 && (m = /^(?:标签|Tags?)\s*[：:]\s*(.+)$/i.exec(trimmed))) {
      const parsedTags = m[1]
        .split(/[,，、;；/]+/)
        .map((t) => t.trim())
        .filter(Boolean);
      tags = tags.concat(parsedTags);
      continue;
    }
    bodyLines.push(line);
  }

  const statement = bodyLines.join("\n").trim() || title;
  const samples = extractSamplesFromMarkdown(text);

  return finalizeImportItem({
    problem_id: pid || slugifyProblemId(title, "md-problem-1"),
    title,
    statement,
    difficulty,
    tags,
    limits: { time_ms: timeMs ?? 1000, memory_mib: memMib ?? 256 },
    samples,
    hidden_cases: [],
    subtasks: [],
    sourceFormat: "markdown",
    sourceFile: `${title}.md`,
  });
}

// ─── 5. Hydro / UOJ / NOI ZIP Package Parser ──────────────────────────────────

function stripCommonRootFolder(entries) {
  if (entries.length === 0) return entries;
  const firstParts = entries[0].path.split("/");
  if (firstParts.length < 2) return entries;
  const candidate = `${firstParts[0]}/`;
  if (entries.every((e) => e.path.startsWith(candidate))) {
    return entries.map((e) => ({
      ...e,
      path: e.path.slice(candidate.length),
    }));
  }
  return entries;
}

export async function parseZipProblemPackage(fileName, arrayBuffer) {
  const rawEntries = await parseZipBuffer(arrayBuffer);
  const entries = stripCommonRootFolder(rawEntries);
  const warnings = [];

  const byLower = new Map();
  for (const e of entries) {
    byLower.set(e.path.toLowerCase(), e);
  }

  const findFirst = (candidates) => {
    for (const c of candidates) {
      const hit = byLower.get(c.toLowerCase());
      if (hit) return hit;
    }
    return null;
  };

  const meta = Object.create(null);
  const problemJsonEntry = findFirst(["problem.json", "meta.json"]);
  if (problemJsonEntry) {
    try {
      const parsed = safeJsonParse(problemJsonEntry.text());
      if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
        assignSafeObjectKeys(meta, parsed);
      }
    } catch (_) {
      warnings.push("problem.json 解析失败，已忽略");
    }
  }

  const problemYamlEntry = findFirst(["problem.yaml", "problem.yml"]);
  if (problemYamlEntry) {
    assignSafeObjectKeys(meta, parseSimpleYaml(problemYamlEntry.text()));
  }

  const configYamlEntry = findFirst(["testdata/config.yaml", "testdata/config.yml", "config.yaml", "config.yml"]);
  let configYaml = {};
  if (configYamlEntry) {
    configYaml = parseSimpleYaml(configYamlEntry.text());
  }

  const uojConfEntry = findFirst(["testdata/problem.conf", "problem.conf"]);
  let uojConf = {};
  if (uojConfEntry) {
    uojConf = parseUojProblemConf(uojConfEntry.text());
  }

  const mdEntry = findFirst([
    "problem_zh.md",
    "problem_zh_cn.md",
    "problem.md",
    "statement.md",
    "description.md",
    "readme.md",
  ]);
  const mdText = mdEntry ? mdEntry.text() : "";

  const paired = pairTestCaseFiles(entries);
  warnings.push(...paired.warnings);

  const baseName = String(fileName || "imported-zip").replace(/\.zip$/i, "");
  let title = String(meta.title || configYaml.title || "").trim();
  let statement = mdText.trim();
  let samples = paired.samples;

  if (mdText) {
    const mdParsed = parseMarkdownProblem(mdText, title || baseName);
    if (!title) title = mdParsed.title;
    statement = mdParsed.statement;
    if (samples.length === 0 && mdParsed.samples.length > 0) {
      samples = mdParsed.samples;
    }
  }
  if (!title) title = baseName || "导入题目";
  if (!statement) statement = title;

  // Limits from problem.yaml / config.yaml / UOJ problem.conf
  const timeMs =
    parseTimeMs(meta.limits?.time_ms ?? meta.time_limit ?? meta.time ?? configYaml.time ?? configYaml.time_limit ?? uojConf.time_limit) ??
    1000;
  const memMib =
    parseMemoryMib(meta.limits?.memory_mib ?? meta.memory_limit ?? meta.memory ?? configYaml.memory ?? configYaml.memory_limit ?? uojConf.memory_limit) ??
    256;

  // Tags & Difficulty
  const rawTags = meta.tags ?? meta.tag ?? configYaml.tags ?? [];
  const tags = Array.isArray(rawTags)
    ? rawTags
    : String(rawTags || "")
        .split(/[,，、]+/)
        .map((t) => t.trim())
        .filter(Boolean);
  const difficulty = meta.difficulty ?? configYaml.difficulty ?? "unrated";

  // Subtasks: apply explicit config.yaml subtask scores when lengths align
  let subtasks = paired.subtasks;
  if (Array.isArray(configYaml.subtasks) && configYaml.subtasks.length > 0 && paired.hidden_cases.length > 0) {
    const cfgScores = configYaml.subtasks
      .map((s) => Number(s?.score ?? s?.score_basis_points ?? 0))
      .filter((n) => n > 0);
    if (cfgScores.length === subtasks.length && subtasks.length > 0) {
      subtasks = distributeBasisPoints(
        subtasks.map((st) => st.case_count),
        cfgScores,
      );
    }
  }

  // Judge mode (checker / interactor)
  let judgeMode = "text";
  let checkerSource = null;
  let interactorSource = null;
  const interactorEntry = entries.find((e) => /(^|\/)interactor\.(cpp|cc|cxx|py)$/i.test(e.path));
  const checkerEntry = entries.find((e) => /(^|\/)(checker|spj|chk)\.(cpp|cc|cxx|py)$/i.test(e.path));
  if (interactorEntry) {
    judgeMode = "interactive";
    interactorSource = interactorEntry.text();
  } else if (checkerEntry) {
    judgeMode = "checker";
    checkerSource = checkerEntry.text();
  }

  // Reference solutions (solution/*.(py|cpp) or std.(py|cpp))
  const references = [];
  for (const e of entries) {
    if (
      /(^|\/)(solutions?|std)\/[^/]+\.(py|cpp|cc|cxx|c)$/i.test(e.path) ||
      /^(std|solution)\.(py|cpp|cc|cxx)$/i.test(e.path)
    ) {
      const ext = e.path.slice(e.path.lastIndexOf(".") + 1).toLowerCase();
      const lang = normalizeReferenceLanguage(ext);
      if (lang) {
        references.push({ language: lang, source: e.text() });
      }
    }
  }

  const isTestdataOnly = !problemYamlEntry && !problemJsonEntry && !mdEntry && (paired.hidden_cases.length > 0 || samples.length > 0);
  const rawPid = meta.pid || meta.problem_id || meta.id || baseName;

  return finalizeImportItem({
    problem_id: slugifyProblemId(rawPid, "zip-problem-1"),
    revision: meta.revision || "v1",
    title,
    statement,
    difficulty,
    tags,
    limits: { time_ms: timeMs, memory_mib: memMib, time_policy: meta.limits?.time_policy },
    samples,
    hidden_cases: paired.hidden_cases,
    subtasks,
    judgeMode,
    checkerSource,
    interactorSource,
    references,
    orphans: paired.orphans,
    warnings,
    sourceFormat: "zip",
    sourceFile: fileName || "package.zip",
    isTestdataOnly,
  });
}

// ─── 6. FreeProblemSet (FPS) XML Parser ───────────────────────────────────────

function safeFromCodePoint(cp) {
  if (!Number.isInteger(cp) || cp <= 0 || cp > 0x10ffff) return "";
  try {
    return String.fromCodePoint(cp);
  } catch {
    return "";
  }
}

function decodeXmlEntities(str) {
  return String(str ?? "")
    .replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, "$1")
    .replace(/&nbsp;/gi, " ")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&#x([0-9a-fA-F]+);/g, (_, hex) => safeFromCodePoint(parseInt(hex, 16)))
    .replace(/&#(\d+);/g, (_, dec) => safeFromCodePoint(parseInt(dec, 10)))
    .replace(/&amp;/g, "&");
}

function stripDangerousHtmlBlocks(str) {
  return String(str ?? "")
    .replace(/<(script|style|iframe|object|embed|applet|noscript|template|svg|math)\b[^>]*>[\s\S]*?<\/\1\s*>/gi, "")
    .replace(/<(script|style|iframe|object|embed|applet|noscript|template|svg|math)\b[^>]*\/?>/gi, "")
    .replace(/<\/(script|style|iframe|object|embed|applet|noscript|template|svg|math)\s*>/gi, "");
}

function htmlToPlainMarkdown(raw) {
  let text = normalizeNewlines(raw);
  text = stripDangerousHtmlBlocks(text);
  if (/<[a-z][\s\S]*>/i.test(text)) {
    text = text
      .replace(/<br\s*\/?>/gi, "\n")
      .replace(/<\/p>/gi, "\n\n")
      .replace(/<\/div>/gi, "\n")
      .replace(/<li[^>]*>/gi, "- ")
      .replace(/<\/li>/gi, "\n")
      .replace(/<pre[^>]*>([\s\S]*?)<\/pre>/gi, (_, inner) => `\n\`\`\`\n${stripDangerousHtmlBlocks(inner).replace(/<[^>]+>/g, "").trim()}\n\`\`\`\n`)
      .replace(/<code[^>]*>([\s\S]*?)<\/code>/gi, (_, inner) => `\`${stripDangerousHtmlBlocks(inner).replace(/<[^>]+>/g, "")}\``)
      .replace(/<h([1-6])[^>]*>([\s\S]*?)<\/h\1>/gi, (_, lvl, inner) => `\n${"#".repeat(Number(lvl))} ${stripDangerousHtmlBlocks(inner).replace(/<[^>]+>/g, "").trim()}\n`)
      .replace(/<[^>]+>/g, "");
  }
  text = decodeXmlEntities(text);
  // Defense-in-depth: strip any entity-encoded <script>/<iframe>/etc. blocks revealed after decoding
  text = stripDangerousHtmlBlocks(text);
  return text
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

function extractXmlTagNodesFallback(itemXml, tagName) {
  const out = [];
  const re = new RegExp(`<${tagName}\\b([^>]*)>([\\s\\S]*?)<\\/${tagName}>`, "gi");
  let m;
  while ((m = re.exec(itemXml)) !== null) {
    const attrs = Object.create(null);
    const attrRe = /([A-Za-z0-9_-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;
    let am;
    while ((am = attrRe.exec(m[1] || "")) !== null) {
      const k = am[1].toLowerCase();
      if (!isForbiddenKey(k)) {
        attrs[k] = am[2] ?? am[3] ?? "";
      }
    }
    const rawBody = m[2];
    const cdataMatch = /^\s*<!\[CDATA\[([\s\S]*?)\]\]>\s*$/.exec(rawBody);
    const value = cdataMatch ? cdataMatch[1] : decodeXmlEntities(rawBody);
    out.push({ attrs, value });
  }
  return out;
}

function parseFpsItemsWithDom(xmlText) {
  if (typeof DOMParser !== "function") return null;
  try {
    const doc = new DOMParser().parseFromString(xmlText, "application/xml");
    if (doc.querySelector("parsererror")) return null;
    const itemEls = Array.from(doc.getElementsByTagName("item")).slice(0, MAX_IMPORT_ITEMS);
    if (itemEls.length === 0) return null;

    return itemEls.map((el) => {
      const readAll = (tag) =>
        Array.from(el.getElementsByTagName(tag)).map((node) => {
          const attrs = Object.create(null);
          for (const attr of Array.from(node.attributes || [])) {
            const k = attr.name.toLowerCase();
            if (!isForbiddenKey(k)) {
              attrs[k] = attr.value;
            }
          }
          return { attrs, value: node.textContent ?? "" };
        });
      return {
        title: readAll("title")[0]?.value ?? "",
        time: readAll("time_limit")[0] ?? null,
        memory: readAll("memory_limit")[0] ?? null,
        description: readAll("description")[0]?.value ?? "",
        input: readAll("input")[0]?.value ?? "",
        output: readAll("output")[0]?.value ?? "",
        hint: readAll("hint")[0]?.value ?? "",
        source: readAll("source")[0]?.value ?? "",
        sampleInputs: readAll("sample_input").map((n) => n.value),
        sampleOutputs: readAll("sample_output").map((n) => n.value),
        testInputs: readAll("test_input").map((n) => n.value),
        testOutputs: readAll("test_output").map((n) => n.value),
        solutions: readAll("solution"),
      };
    });
  } catch (_) {
    return null;
  }
}

function parseFpsItemsFallback(xmlText) {
  const items = [];
  const itemRe = /<item\b[^>]*>([\s\S]*?)<\/item>/gi;
  let m;
  while ((m = itemRe.exec(xmlText)) !== null) {
    const body = m[1];
    items.push({
      title: extractXmlTagNodesFallback(body, "title")[0]?.value ?? "",
      time: extractXmlTagNodesFallback(body, "time_limit")[0] ?? null,
      memory: extractXmlTagNodesFallback(body, "memory_limit")[0] ?? null,
      description: extractXmlTagNodesFallback(body, "description")[0]?.value ?? "",
      input: extractXmlTagNodesFallback(body, "input")[0]?.value ?? "",
      output: extractXmlTagNodesFallback(body, "output")[0]?.value ?? "",
      hint: extractXmlTagNodesFallback(body, "hint")[0]?.value ?? "",
      source: extractXmlTagNodesFallback(body, "source")[0]?.value ?? "",
      sampleInputs: extractXmlTagNodesFallback(body, "sample_input").map((n) => n.value),
      sampleOutputs: extractXmlTagNodesFallback(body, "sample_output").map((n) => n.value),
      testInputs: extractXmlTagNodesFallback(body, "test_input").map((n) => n.value),
      testOutputs: extractXmlTagNodesFallback(body, "test_output").map((n) => n.value),
      solutions: extractXmlTagNodesFallback(body, "solution"),
    });
  }
  return items;
}

export function parseFpsXml(xmlText, fileName = "fps.xml") {
  const src = normalizeNewlines(xmlText);
  if (src.length > MAX_IMPORT_TEXT_BYTES) {
    throw new Error(`XML 文件体积超过安全限制（上限 ${Math.round(MAX_IMPORT_TEXT_BYTES / (1024 * 1024))} MiB）`);
  }
  if (/<!(?:DOCTYPE|ENTITY)\b/i.test(src)) {
    throw new Error("XML 包含不安全的 DOCTYPE / ENTITY 声明，已拒绝解析（防范实体扩展 DoS）");
  }
  const rawItems = (parseFpsItemsWithDom(src) || parseFpsItemsFallback(src)).slice(0, MAX_IMPORT_ITEMS);
  if (rawItems.length === 0) {
    throw new Error("未在 XML 中检测到有效的 FPS <item> 题目节点");
  }

  const items = rawItems.map((it, idx) => {
    const warnings = [];
    const title = htmlToPlainMarkdown(it.title) || `FPS 题目 ${idx + 1}`;
    const timeMs = parseTimeMs(it.time?.value, it.time?.attrs?.unit || "s") ?? 1000;
    const memMib = parseMemoryMib(it.memory?.value, it.memory?.attrs?.unit || "mb") ?? 256;

    const sections = [];
    const desc = htmlToPlainMarkdown(it.description);
    if (desc) sections.push(desc);
    const inpDesc = htmlToPlainMarkdown(it.input);
    if (inpDesc) sections.push(`## 输入格式\n\n${inpDesc}`);
    const outDesc = htmlToPlainMarkdown(it.output);
    if (outDesc) sections.push(`## 输出格式\n\n${outDesc}`);
    const hintDesc = htmlToPlainMarkdown(it.hint);
    if (hintDesc) sections.push(`## 提示\n\n${hintDesc}`);
    const statement = sections.join("\n\n").trim() || title;

    const sampleCount = Math.min(it.sampleInputs.length, it.sampleOutputs.length);
    const samples = [];
    for (let i = 0; i < sampleCount; i++) {
      samples.push({
        id: `sample-${i + 1}`,
        input: normalizeNewlines(it.sampleInputs[i]),
        expected: normalizeNewlines(it.sampleOutputs[i]),
      });
    }

    const testCount = Math.min(it.testInputs.length, it.testOutputs.length);
    if (it.testInputs.length !== it.testOutputs.length) {
      warnings.push(
        `FPS 测试点数量不匹配（test_input: ${it.testInputs.length}, test_output: ${it.testOutputs.length}），已配对前 ${testCount} 组`,
      );
    }
    const hidden_cases = [];
    for (let i = 0; i < testCount; i++) {
      hidden_cases.push({
        input: normalizeNewlines(it.testInputs[i]),
        expected: normalizeNewlines(it.testOutputs[i]),
      });
    }

    const references = [];
    for (const sol of it.solutions) {
      const lang = normalizeReferenceLanguage(sol.attrs?.language);
      if (lang && sol.value.trim()) {
        references.push({ language: lang, source: sol.value });
      }
    }

    const tags = htmlToPlainMarkdown(it.source)
      .split(/[,，、;；]+/)
      .map((t) => t.trim())
      .filter(Boolean);

    return finalizeImportItem({
      problem_id: slugifyProblemId(title, `fps-${idx + 1}`),
      fallbackId: `fps-${idx + 1}`,
      title,
      statement,
      difficulty: "unrated",
      tags,
      limits: { time_ms: timeMs, memory_mib: memMib },
      samples,
      hidden_cases,
      subtasks: hidden_cases.length > 0 ? [{ case_count: hidden_cases.length, score_basis_points: 10000 }] : [],
      references,
      warnings,
      sourceFormat: "fps-xml",
      sourceFile: fileName,
    });
  });
  return deduplicateProblemIds(items);
}

// ─── 7. CodeNexus JSON Parser & Exporter ──────────────────────────────────────

function normalizeJsonProblemObj(obj, idx, fileName) {
  if (!obj || typeof obj !== "object") {
    throw new Error(`JSON 第 ${idx + 1} 项不是有效的题目对象`);
  }
  const core = obj.problem && typeof obj.problem === "object" ? obj.problem : obj;
  const checkerSource = obj.checker_source ?? obj.checkerSource ?? null;
  const interactorSource = obj.interactor_source ?? obj.interactorSource ?? null;
  let judgeMode = obj.judge_mode || obj.judgeMode || "text";
  if (judgeMode === "text") {
    if (interactorSource) judgeMode = "interactive";
    else if (checkerSource) judgeMode = "checker";
  }

  return finalizeImportItem({
    problem_id: core.problem_id || core.id || obj.problem_id || obj.id || slugifyProblemId(core.title, `json-${idx + 1}`),
    fallbackId: `json-${idx + 1}`,
    revision: core.revision || obj.revision || "v1",
    title: core.title || obj.title || `导入题目 ${idx + 1}`,
    statement: core.statement || obj.statement || "",
    difficulty: core.difficulty || obj.difficulty || "unrated",
    tags: core.tags || obj.tags || [],
    limits: core.limits || obj.limits || {
      time_ms: core.timeLimitMs ?? obj.timeLimitMs ?? 1000,
      memory_mib: core.memoryLimitMb ?? obj.memoryLimitMb ?? 256,
    },
    samples: core.samples || obj.samples || [],
    hidden_cases: obj.hidden_cases || obj.hiddenCases || core.hidden_cases || [],
    subtasks: obj.subtasks || core.subtasks || [],
    judgeMode,
    checkerSource,
    interactorSource,
    references: obj.references || core.references || [],
    sourceFormat: "json",
    sourceFile: fileName,
  });
}

export function parseCodeNexusJson(jsonText, fileName = "problems.json") {
  let parsed;
  try {
    parsed = safeJsonParse(jsonText);
  } catch (err) {
    throw new Error(`JSON 解析失败：${err.message}`);
  }

  let list;
  if (Array.isArray(parsed)) {
    list = parsed;
  } else if (parsed && typeof parsed === "object" && Array.isArray(parsed.problems)) {
    list = parsed.problems;
  } else if (parsed && typeof parsed === "object") {
    list = [parsed];
  } else {
    throw new Error("JSON 顶层必须是题目对象、数组或 { problems: [...] }");
  }

  if (list.length === 0) {
    throw new Error("JSON 中未包含任何题目");
  }
  if (list.length > MAX_IMPORT_ITEMS) {
    throw new Error(`JSON 题目数量 (${list.length}) 超过单次安全上限 (${MAX_IMPORT_ITEMS})`);
  }

  return deduplicateProblemIds(list.map((obj, idx) => normalizeJsonProblemObj(obj, idx, fileName)));
}

export function exportProblemToJson(draftObj) {
  const core = draftObj?.problem && typeof draftObj.problem === "object" ? draftObj.problem : draftObj || {};
  const payload = buildDraftPayload({
    title: core.title ?? draftObj?.title,
    statement: core.statement ?? draftObj?.statement,
    difficulty: core.difficulty ?? draftObj?.difficulty,
    tags: core.tags ?? draftObj?.tags,
    limits: core.limits ?? draftObj?.limits ?? {
      time_ms: core.timeLimitMs ?? draftObj?.timeLimitMs ?? 1000,
      memory_mib: core.memoryLimitMb ?? draftObj?.memoryLimitMb ?? 256,
    },
    samples: core.samples ?? draftObj?.samples ?? [],
    hidden_cases: draftObj?.hidden_cases ?? draftObj?.hiddenCases ?? core.hidden_cases ?? [],
    subtasks: draftObj?.subtasks ?? core.subtasks ?? [],
  });

  const out = {
    schema: "codenexus-problem/v2",
    problem_id: String(core.problem_id || core.id || draftObj?.problem_id || draftObj?.id || slugifyProblemId(payload.title)),
    revision: String(core.revision || draftObj?.revision || "v1"),
    ...payload,
  };

  const checker = draftObj?.checker_source ?? draftObj?.checkerSource ?? null;
  const interactor = draftObj?.interactor_source ?? draftObj?.interactorSource ?? null;
  if (interactor) {
    out.judge_mode = "interactive";
    out.interactor_source = normalizeNewlines(interactor);
  } else if (checker) {
    out.judge_mode = "checker";
    out.checker_source = normalizeNewlines(checker);
  }

  const refs = Array.isArray(draftObj?.references) ? draftObj.references : [];
  const validRefs = refs
    .map((r) => ({
      language: normalizeReferenceLanguage(r?.language),
      source: normalizeNewlines(r?.source ?? ""),
    }))
    .filter((r) => r.language && r.source.trim());
  if (validRefs.length > 0) {
    out.references = validRefs.slice(0, MAX_REFERENCE_SOLUTIONS);
  }

  return `${JSON.stringify(out, null, 2)}\n`;
}

// ─── 8. Unified Multi-File Importer ───────────────────────────────────────────

export async function importFiles(fileList) {
  const files = Array.from(fileList || []);
  const items = [];
  const looseEntries = [];
  const warnings = [];
  let looseSamples = [];
  let looseHidden = [];
  let looseOrphans = [];

  for (const file of files) {
    const name = String(file?.name || "untitled");
    const lower = name.toLowerCase();

    try {
      if (typeof file?.size === "number" && file.size > MAX_ZIP_FILE_BYTES) {
        throw new Error(`文件体积超过安全上限（${Math.round(MAX_ZIP_FILE_BYTES / (1024 * 1024))} MiB）`);
      }
      if (lower.endsWith(".zip")) {
        const buf = await file.arrayBuffer();
        const item = await parseZipProblemPackage(name, buf);
        items.push(item);
        if (item.hidden_cases.length > 0 || item.samples.length > 0) {
          looseSamples = looseSamples.concat(item.samples);
          looseHidden = looseHidden.concat(item.hidden_cases);
          looseOrphans = looseOrphans.concat(item.orphans);
        }
      } else if (lower.endsWith(".xml")) {
        const text = await file.text();
        const parsed = parseFpsXml(text, name);
        items.push(...parsed);
      } else if (lower.endsWith(".json")) {
        const text = await file.text();
        const parsed = parseCodeNexusJson(text, name);
        items.push(...parsed);
      } else if (lower.endsWith(".md") || lower.endsWith(".markdown")) {
        const text = await file.text();
        const base = name.replace(/\.(md|markdown)$/i, "");
        items.push(parseMarkdownProblem(text, base));
      } else if (/\.(in|inp|input|out|ans|sol|output|txt)$/i.test(lower)) {
        const text = await file.text();
        looseEntries.push({ path: name, content: text });
      } else {
        warnings.push(`已跳过不支持的文件类型：${name}`);
      }
    } catch (err) {
      warnings.push(`${name}：${err?.message || "解析失败"}`);
    }
  }

  let looseCases = null;
  if (looseEntries.length > 0) {
    const paired = pairTestCaseFiles(looseEntries);
    looseSamples = looseSamples.concat(paired.samples);
    looseHidden = looseHidden.concat(paired.hidden_cases);
    looseOrphans = looseOrphans.concat(paired.orphans);
    warnings.push(...paired.warnings);
  }

  if (looseSamples.length > 0 || looseHidden.length > 0 || looseOrphans.length > 0) {
    const cappedHidden = looseHidden.slice(0, MAX_HIDDEN_CASES);
    const reindexedSamples = looseSamples.map((s, idx) => ({
      id: `sample-${idx + 1}`,
      input: s.input,
      expected: s.expected,
    }));
    looseCases = {
      samples: reindexedSamples,
      hidden_cases: cappedHidden,
      subtasks: cappedHidden.length > 0 ? [{ case_count: cappedHidden.length, score_basis_points: 10000 }] : [],
      orphans: looseOrphans,
      warnings: looseOrphans.length > 0 ? [`未配对文件：${looseOrphans.join("、")}`] : [],
    };
  }

  deduplicateProblemIds(items);
  return { items, looseCases, warnings };
}
