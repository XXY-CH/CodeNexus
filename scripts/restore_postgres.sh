#!/usr/bin/env bash
# CodeNexus PostgreSQL Verified Restore Script
# Usage:
#   # Single-database / explicit CODENEXUS_DATABASE_URL mode:
#   CODENEXUS_DATABASE_URL="postgres://..." ./scripts/restore_postgres.sh <dump_file> [--dry-run | --yes]
#
#   # Independent logical-domain restore (touches ONLY the targeted domain DB):
#   CODENEXUS_TEACHING_DATABASE_URL="postgres://.../codenexus_teaching" \
#   ./scripts/restore_postgres.sh --domain teaching <dump_file> [--dry-run | --yes]
#
# Notes:
#   - --yes requires the accompanying <dump_file>.sha256 checksum.
#   - --dry-run inspects and verifies the dump via pg_restore --list without modifying the DB.
#   - --yes performs an atomic clean restore into the target database URI.

set -euo pipefail
umask 077

DOMAIN=""
DUMP_FILE=""
MODE="--dry-run"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --domain)
      if [[ $# -lt 2 ]]; then
        echo "ERROR: --domain requires one of: core, community, learning, teaching" >&2
        exit 1
      fi
      DOMAIN="$2"
      shift 2
      ;;
    --dry-run|--yes)
      MODE="$1"
      shift
      ;;
    -h|--help)
      sed -n '2,15p' "$0"
      exit 0
      ;;
    --*)
      echo "ERROR: Unrecognized flag '$1'. Pass --domain <name>, --dry-run, or --yes." >&2
      exit 1
      ;;
    *)
      if [[ -z "$DUMP_FILE" ]]; then
        DUMP_FILE="$1"
      else
        echo "ERROR: Unexpected positional argument: $1" >&2
        exit 1
      fi
      shift
      ;;
  esac
done

if [[ -z "$DUMP_FILE" ]]; then
  echo "Usage: $0 [--domain core|community|learning|teaching] <dump_file> [--dry-run | --yes]" >&2
  exit 1
fi

if [[ ! -f "$DUMP_FILE" ]]; then
  echo "ERROR: Dump file not found: $DUMP_FILE" >&2
  exit 1
fi

command -v pg_restore >/dev/null 2>&1 || { echo "ERROR: pg_restore not found in PATH." >&2; exit 1; }

case "$DOMAIN" in
  ""|core) TARGET_VAR="CODENEXUS_DATABASE_URL" ;;
  community) TARGET_VAR="CODENEXUS_COMMUNITY_DATABASE_URL" ;;
  learning) TARGET_VAR="CODENEXUS_LEARNING_DATABASE_URL" ;;
  teaching) TARGET_VAR="CODENEXUS_TEACHING_DATABASE_URL" ;;
  *) echo "ERROR: Unsupported domain '$DOMAIN'." >&2; exit 1 ;;
esac
if [[ "${DUMP_FILE##*/}" =~ ^codenexus-(core|community|learning|teaching)- ]] \
   && [[ "${BASH_REMATCH[1]}" != "${DOMAIN:-core}" ]]; then
  echo "ERROR: Archive domain does not match the requested target. Check --domain." >&2
  exit 1
fi

SHA_FILE="${DUMP_FILE}.sha256"
if [[ -f "$SHA_FILE" ]]; then
  # Hash the selected archive itself, regardless of paths in the sidecar.
  expected="$(awk 'NR==1 {print $1} NR>1 {exit 1}' "$SHA_FILE")"
  if command -v shasum >/dev/null 2>&1; then
    actual="$(shasum -a 256 < "$DUMP_FILE")"
  else
    actual="$(sha256sum < "$DUMP_FILE")"
  fi
  if [[ "$expected" != "${actual%% *}" ]]; then
    echo "ERROR: SHA-256 checksum mismatch for $DUMP_FILE" >&2
    exit 1
  fi
elif [[ "$MODE" == --yes ]]; then
  echo "ERROR: Verified restore requires $SHA_FILE" >&2
  exit 1
else
  echo "[restore] WARNING: Missing checksum. Checking archive structure only." >&2
fi

TOC_COUNT="$(pg_restore --list "$DUMP_FILE" | grep -v '^;' | wc -l | tr -d ' ')"
echo "[restore] Archive verified (${TOC_COUNT} objects in pg_restore TOC)."

if [[ "$MODE" == "--dry-run" ]]; then
  echo "[restore] Dry-run complete. Re-run with --yes to restore into target database."
  exit 0
fi

if [[ -z "${!TARGET_VAR:-}" ]]; then
  echo "ERROR: $TARGET_VAR is required for --yes restore." >&2
  exit 1
fi

CLIENT="$(dirname "$0")/postgres_client.py"
PSQL=(python3 "$CLIENT" "$TARGET_VAR" psql -X -v ON_ERROR_STOP=1)
RESTORE_FLAGS=(--clean --if-exists --no-owner --no-privileges --exit-on-error)
CLIENT_MAJOR="$(pg_restore --version | sed -E 's/^[^0-9]*([0-9]+)\..*/\1/')"
SERVER_VER_NUM="$("${PSQL[@]}" -Atc 'SHOW server_version_num')"
echo "[restore] Restoring $DUMP_FILE into ${DOMAIN:-default} database (single transaction)..."
if [[ "$CLIENT_MAJOR" -ge 17 && "$SERVER_VER_NUM" -lt 170000 ]]; then
  # Finish decoding before connecting psql for writes. Otherwise an upstream
  # failure can look like a successful EOF and commit a partial restore.
  SQL_FILE="$(mktemp "${TMPDIR:-/tmp}/codenexus-restore.XXXXXXXX")"
  trap 'rm -f "$SQL_FILE"' EXIT
  # Only filter the prologue. COPY data may contain the same literal text.
  pg_restore "${RESTORE_FLAGS[@]}" --file=- "$DUMP_FILE" \
    | sed '1,/^SET client_encoding = /{ /^SET transaction_timeout = 0;$/d; }' > "$SQL_FILE"
  "${PSQL[@]}" --single-transaction -f - < "$SQL_FILE" >/dev/null
else
  python3 "$CLIENT" "$TARGET_VAR" pg_restore "${RESTORE_FLAGS[@]}" --single-transaction "$DUMP_FILE"
fi

echo "[restore] Restore succeeded cleanly (${DOMAIN:-default})."
