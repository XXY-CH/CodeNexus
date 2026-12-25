/**
 * CodeNexus V2 — Pure Deterministic Contest Scoreboard Replay Engine (D3)
 *
 * Replays chronological contest events for ACM, IOI, and OI formats with
 * shared-rank calculation, First Blood tracking, and rank transition deltas.
 * Zero external dependencies; Safari 15.4+ compatible.
 */

/**
 * Compute scoreboard state at a given elapsed second cutoff.
 * @param {object} replay - Response from GET /v2/contests/{id}/scoreboard/replay
 * @param {number} cutoffSec - Inclusive elapsed seconds from contest start
 * @param {Map<string, number>|null} [prevRankMap] - Previous snapshot ranks for delta badges
 */
export function computeReplaySnapshot(replay, cutoffSec, prevRankMap = null) {
  if (!replay || !Array.isArray(replay.entrants)) {
    return { rows: [], processedCount: 0, recentEvents: [], rankMap: new Map() };
  }
  const format = String(replay.format || "ACM").toUpperCase();
  const penaltyPerWrong = Number.isFinite(replay.penalty_minutes) ? replay.penalty_minutes : 20;
  const maxSec = Math.max(0, Number(cutoffSec) || 0);
  const events = Array.isArray(replay.events) ? replay.events : [];

  const entrantMap = new Map();
  for (const e of replay.entrants) {
    entrantMap.set(e.entrant_id, {
      entrant_id: e.entrant_id,
      display_name: e.display_name || e.entrant_id,
      team_id: e.team_id || null,
      members: Array.isArray(e.members) ? e.members : [],
      acm: new Map(),
      scored: new Map(),
    });
  }

  const firstBloodByProblem = new Map();
  const applied = [];

  for (let i = 0; i < events.length; i += 1) {
    const ev = events[i];
    const elapsed = Number(ev.elapsed_sec) || 0;
    if (elapsed > maxSec) break;
    applied.push(ev);

    let ent = entrantMap.get(ev.entrant_id);
    if (!ent) {
      ent = {
        entrant_id: ev.entrant_id,
        display_name: ev.entrant_name || ev.entrant_id,
        team_id: null,
        members: [],
        acm: new Map(),
        scored: new Map(),
      };
      entrantMap.set(ev.entrant_id, ent);
    }

    const pid = ev.problem_id;
    const bp = Math.max(0, Math.min(10000, Number(ev.score_basis_points) || 0));

    if (format === "ACM") {
      let cell = ent.acm.get(pid);
      if (!cell) {
        cell = { solved: false, wrong_attempts: 0, solve_minutes: null, first_blood: false };
        ent.acm.set(pid, cell);
      }
      if (cell.solved) continue;
      if (ev.verdict === "accepted") {
        cell.solved = true;
        cell.solve_minutes = Math.max(0, Math.floor(elapsed / 60));
        if (!firstBloodByProblem.has(pid)) {
          firstBloodByProblem.set(pid, ent.entrant_id);
          cell.first_blood = true;
        }
      } else {
        cell.wrong_attempts += 1;
      }
    } else if (format === "IOI") {
      const prev = ent.scored.get(pid);
      if (prev === undefined || bp > prev) {
        ent.scored.set(pid, bp);
      }
    } else {
      // OI: latest official submission determines score
      ent.scored.set(pid, bp);
    }
  }

  const rows = [];
  for (const ent of entrantMap.values()) {
    if (format === "ACM") {
      let solved = 0;
      let penaltyMinutes = 0;
      const problemResults = {};
      for (const [pid, cell] of ent.acm.entries()) {
        problemResults[pid] = { ...cell };
        if (cell.solved) {
          solved += 1;
          penaltyMinutes += (cell.solve_minutes || 0) + penaltyPerWrong * cell.wrong_attempts;
        }
      }
      rows.push({
        entrant_id: ent.entrant_id,
        display_name: ent.display_name,
        team_id: ent.team_id,
        members: ent.members,
        rank: 1,
        rankDelta: 0,
        solved,
        penalty_minutes: penaltyMinutes,
        total_basis_points: null,
        problem_basis_points: null,
        problem_results: problemResults,
      });
    } else {
      let solved = 0;
      let totalBp = 0;
      const problemBp = {};
      for (const [pid, bp] of ent.scored.entries()) {
        problemBp[pid] = bp;
        totalBp += bp;
        if (bp === 10000) solved += 1;
      }
      rows.push({
        entrant_id: ent.entrant_id,
        display_name: ent.display_name,
        team_id: ent.team_id,
        members: ent.members,
        rank: 1,
        rankDelta: 0,
        solved,
        penalty_minutes: 0,
        total_basis_points: totalBp,
        problem_basis_points: problemBp,
        problem_results: null,
      });
    }
  }

  rows.sort((a, b) => {
    if (format === "ACM") {
      if (b.solved !== a.solved) return b.solved - a.solved;
      if (a.penalty_minutes !== b.penalty_minutes) return a.penalty_minutes - b.penalty_minutes;
    } else {
      if (b.total_basis_points !== a.total_basis_points) return b.total_basis_points - a.total_basis_points;
    }
    return a.entrant_id < b.entrant_id ? -1 : a.entrant_id > b.entrant_id ? 1 : 0;
  });

  const rankMap = new Map();
  for (let i = 0; i < rows.length; i += 1) {
    const cur = rows[i];
    if (i > 0) {
      const prev = rows[i - 1];
      const tied = format === "ACM"
        ? prev.solved === cur.solved && prev.penalty_minutes === cur.penalty_minutes
        : prev.total_basis_points === cur.total_basis_points;
      cur.rank = tied ? prev.rank : i + 1;
    } else {
      cur.rank = 1;
    }
    rankMap.set(cur.entrant_id, cur.rank);
    if (prevRankMap && prevRankMap.has(cur.entrant_id)) {
      cur.rankDelta = prevRankMap.get(cur.entrant_id) - cur.rank;
    }
  }

  const recentEvents = applied.slice(-6).reverse();
  return {
    rows,
    processedCount: applied.length,
    recentEvents,
    rankMap,
  };
}

/**
 * Format elapsed seconds into H:MM:SS or MM:SS for the replay clock.
 * @param {number} sec
 */
export function formatReplayClock(sec) {
  const s = Math.max(0, Math.floor(Number(sec) || 0));
  const hrs = Math.floor(s / 3600);
  const mins = Math.floor((s % 3600) / 60);
  const rem = s % 60;
  const pad = (n) => (n < 10 ? `0${n}` : String(n));
  return hrs > 0 ? `${hrs}:${pad(mins)}:${pad(rem)}` : `${pad(mins)}:${pad(rem)}`;
}
