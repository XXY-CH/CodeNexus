# Teacher problem similarity

The nine-language judge and the reference comparison API have separate language sets. For draft CPU limits, use `limits.time_policy` on the draft endpoint. Structural comparisons use source and language only. [Draft API](backend-api.md#教师出题)

The teacher API compares two exact problem revisions using structural evidence from Python 3 or C++ reference solutions. Use the same-origin browser session or a Bearer lease. Cookie-authenticated PUT and POST requests must include the configured Origin. All responses carry `Cache-Control: no-store`.

| Method and path | Behavior |
| --- | --- |
| GET `/v2/teacher/problems/{id}/revisions/{revision}/reference-solutions` | Read the revision's saved references as `{"references":[]}` or an ordered array of reference objects. |
| PUT `/v2/teacher/problems/{id}/revisions/{revision}/reference-solutions` | Replace all saved references in order. An empty array clears them. Returns 204. |
| POST `/v2/teacher/problems/similarity` | Compare the revisions selected by `left` and `right`, each with `problem_id` and `revision`. Returns 200 with evidence. |

Reference objects have `language` (`python3` or `cpp`) and `source` (nonblank UTF-8 without NUL). Each side accepts up to four references, each up to 64 KiB. References can be saved on drafts and remain attached to the same revision when published. Only the problem author can read or replace saved references. Teachers can compare their own drafts, authored revisions, public revisions and legacy revisions for which they have a binding grant. Unavailable revisions return 404. A teacher without ownership sees an empty saved reference list during comparison, even if the public revision has saved references.

An optional `left_references` or `right_references` array replaces the corresponding saved list for that request only. An explicit empty list skips that side. Temporary references still require access to the named revision.

```json
{
  "left": {"problem_id": "sequence-score", "revision": "v2"},
  "right": {"problem_id": "array-score", "revision": "v1"}
}
```

The output contains the overall `status`, per-reference statuses in supplied order, the number of comparable same-language pairs, and a nullable `best_match`. A match reports zero-based reference indices, ordered structural coverage, linked identifier coverage, and distinct shared and linked fragment counts. It contains no source text or fragments. A `structural_candidate` is a lead for reviewing the statements and input/output contracts. The scores measure structural overlap, and similar or dissimilar implementations can have different relationships at the problem level. See the [calibration procedure](similarity-calibration.md).

Comparison and upload each have two concurrent slots per web process. The JSON reader allows 10 seconds, and each parser has a 100 ms progress deadline. The matcher also caps AST depth, traversal size, fingerprint size and fragment count. Busy endpoints return 503, oversized bodies return 413, and invalid input returns 400.
