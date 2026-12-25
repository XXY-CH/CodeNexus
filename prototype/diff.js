// Pure zero-dependency line-level diff engine (B3 Submission Version Diff).
// Compatible with Safari 15.4+ / Chrome 109+ / Firefox 102+ (no regex lookbehinds).

const MAX_DP_CELLS = 2_000_000;

function splitLines(text) {
  if (!text) return [];
  const raw = String(text).replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  const lines = raw.split("\n");
  if (lines.length > 0 && lines[lines.length - 1] === "") {
    lines.pop();
  }
  return lines;
}

/**
 * Compute an exact line-level diff (trimming common prefix/suffix first, then LCS DP
 * with graceful fallback for oversized files so the UI thread never blocks).
 * @param {string} oldText
 * @param {string} newText
 * @returns {{
 *   ops: Array<{ type: "equal" | "add" | "del", oldLine: number | null, newLine: number | null, text: string }>,
 *   added: number,
 *   removed: number,
 *   unchanged: number,
 *   truncated: boolean,
 * }}
 */
export function computeLineDiff(oldText, newText) {
  const a = splitLines(oldText);
  const b = splitLines(newText);

  let prefix = 0;
  const minLen = Math.min(a.length, b.length);
  while (prefix < minLen && a[prefix] === b[prefix]) {
    prefix += 1;
  }

  let suffix = 0;
  while (
    suffix < minLen - prefix &&
    a[a.length - 1 - suffix] === b[b.length - 1 - suffix]
  ) {
    suffix += 1;
  }

  const midA = a.slice(prefix, a.length - suffix);
  const midB = b.slice(prefix, b.length - suffix);

  const ops = [];
  for (let i = 0; i < prefix; i += 1) {
    ops.push({ type: "equal", oldLine: i + 1, newLine: i + 1, text: a[i] });
  }

  let truncated = false;
  if (midA.length === 0 && midB.length === 0) {
    // identical
  } else if (midA.length === 0) {
    for (let j = 0; j < midB.length; j += 1) {
      ops.push({ type: "add", oldLine: null, newLine: prefix + j + 1, text: midB[j] });
    }
  } else if (midB.length === 0) {
    for (let i = 0; i < midA.length; i += 1) {
      ops.push({ type: "del", oldLine: prefix + i + 1, newLine: null, text: midA[i] });
    }
  } else if ((midA.length + 1) * (midB.length + 1) > MAX_DP_CELLS) {
    truncated = true;
    for (let i = 0; i < midA.length; i += 1) {
      ops.push({ type: "del", oldLine: prefix + i + 1, newLine: null, text: midA[i] });
    }
    for (let j = 0; j < midB.length; j += 1) {
      ops.push({ type: "add", oldLine: null, newLine: prefix + j + 1, text: midB[j] });
    }
  } else {
    const m = midA.length;
    const n = midB.length;
    const cols = n + 1;
    const dp = new Uint32Array((m + 1) * cols);

    for (let i = m - 1; i >= 0; i -= 1) {
      const rowOffset = i * cols;
      const nextRowOffset = (i + 1) * cols;
      const lineA = midA[i];
      for (let j = n - 1; j >= 0; j -= 1) {
        if (lineA === midB[j]) {
          dp[rowOffset + j] = dp[nextRowOffset + j + 1] + 1;
        } else {
          const down = dp[nextRowOffset + j];
          const right = dp[rowOffset + j + 1];
          dp[rowOffset + j] = down >= right ? down : right;
        }
      }
    }

    let i = 0;
    let j = 0;
    while (i < m && j < n) {
      if (midA[i] === midB[j]) {
        ops.push({ type: "equal", oldLine: prefix + i + 1, newLine: prefix + j + 1, text: midA[i] });
        i += 1;
        j += 1;
      } else if (dp[(i + 1) * cols + j] >= dp[i * cols + j + 1]) {
        ops.push({ type: "del", oldLine: prefix + i + 1, newLine: null, text: midA[i] });
        i += 1;
      } else {
        ops.push({ type: "add", oldLine: null, newLine: prefix + j + 1, text: midB[j] });
        j += 1;
      }
    }
    while (i < m) {
      ops.push({ type: "del", oldLine: prefix + i + 1, newLine: null, text: midA[i] });
      i += 1;
    }
    while (j < n) {
      ops.push({ type: "add", oldLine: null, newLine: prefix + j + 1, text: midB[j] });
      j += 1;
    }
  }

  for (let k = 0; k < suffix; k += 1) {
    const oldIdx = a.length - suffix + k;
    const newIdx = b.length - suffix + k;
    ops.push({ type: "equal", oldLine: oldIdx + 1, newLine: newIdx + 1, text: a[oldIdx] });
  }

  let added = 0;
  let removed = 0;
  let unchanged = 0;
  for (const op of ops) {
    if (op.type === "add") added += 1;
    else if (op.type === "del") removed += 1;
    else unchanged += 1;
  }

  return { ops, added, removed, unchanged, truncated };
}

/**
 * Pair adjacent delete/add blocks into aligned side-by-side rows.
 * @param {Array<{ type: "equal" | "add" | "del", oldLine: number | null, newLine: number | null, text: string }>} ops
 * @returns {Array<{ left: object | null, right: object | null }>}
 */
export function buildSideBySideRows(ops) {
  const rows = [];
  let i = 0;
  while (i < ops.length) {
    if (ops[i].type === "equal") {
      rows.push({ left: ops[i], right: ops[i] });
      i += 1;
      continue;
    }
    const dels = [];
    const adds = [];
    while (i < ops.length && ops[i].type !== "equal") {
      if (ops[i].type === "del") dels.push(ops[i]);
      else adds.push(ops[i]);
      i += 1;
    }
    const maxCount = Math.max(dels.length, adds.length);
    for (let k = 0; k < maxCount; k += 1) {
      rows.push({ left: dels[k] || null, right: adds[k] || null });
    }
  }
  return rows;
}
