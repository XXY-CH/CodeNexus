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
#   - Verifies accompanying <dump_file>.sha256 checksum if present.
#   - --dry-run inspects and verifies the dump via pg_restore --list without modifying the DB.
#   - --yes performs an atomic clean restore into the target database URI.

set -euo pipefail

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

SHA_FILE="${DUMP_FILE}.sha256"
if [[ -f "$SHA_FILE" ]]; then
  echo "[restore] Verifying SHA-256 checksum (${SHA_FILE})"
  DUMP_DIR="$(cd "$(dirname "$DUMP_FILE")" && pwd)"
  if command -v shasum >/dev/null 2>&1; then
    (cd "$DUMP_DIR" && shasum -a 256 -c "$(basename "$SHA_FILE")")
  elif command -v sha256sum >/dev/null 2>&1; then
    (cd "$DUMP_DIR" && sha256sum -c "$(basename "$SHA_FILE")")
  else
    echo "ERROR: neither shasum nor sha256sum found in PATH." >&2
    exit 1
  fi
else
  echo "[restore] WARNING: No .sha256 file found beside ${DUMP_FILE}; skipping checksum verification." >&2
fi

TOC_COUNT="$(pg_restore --list "$DUMP_FILE" | grep -v '^;' | wc -l | tr -d ' ')"
echo "[restore] Archive verified (${TOC_COUNT} objects in pg_restore TOC)."

if [[ "$MODE" == "--dry-run" ]]; then
  echo "[restore] Dry-run complete. Re-run with --yes to restore into target database."
  exit 0
fi

TARGET_URL=""
TARGET_VAR="CODENEXUS_DATABASE_URL"
if [[ -z "$DOMAIN" || "$DOMAIN" == "core" ]]; then
  TARGET_URL="${CODENEXUS_DATABASE_URL:-}"
  TARGET_VAR="CODENEXUS_DATABASE_URL"
elif [[ "$DOMAIN" == "community" ]]; then
  TARGET_URL="${CODENEXUS_COMMUNITY_DATABASE_URL:-}"
  TARGET_VAR="CODENEXUS_COMMUNITY_DATABASE_URL"
elif [[ "$DOMAIN" == "learning" ]]; then
  TARGET_URL="${CODENEXUS_LEARNING_DATABASE_URL:-}"
  TARGET_VAR="CODENEXUS_LEARNING_DATABASE_URL"
elif [[ "$DOMAIN" == "teaching" ]]; then
  TARGET_URL="${CODENEXUS_TEACHING_DATABASE_URL:-}"
  TARGET_VAR="CODENEXUS_TEACHING_DATABASE_URL"
else
  echo "ERROR: Unsupported domain '${DOMAIN}'. Must be core, community, learning, or teaching." >&2
  exit 1
fi

if [[ -z "$TARGET_URL" ]]; then
  echo "ERROR: ${TARGET_VAR} is required for --yes restore." >&2
  exit 1
fi

echo "[restore] Restoring ${DUMP_FILE} into ${DOMAIN:-default} database (single transaction, clean objects)..."
CLIENT_MAJOR="$(pg_restore --version | sed -E 's/^[^0-9]*([0-9]+)\..*/\1/' || echo 0)"
SERVER_VER_NUM=""
if command -v psql >/dev/null 2>&1; then
  SERVER_VER_NUM="$(psql --dbname="$TARGET_URL" -Atc "SHOW server_version_num" 2>/dev/null || true)"
fi
if [[ "$CLIENT_MAJOR" =~ ^[0-9]+$ ]] && [[ "$CLIENT_MAJOR" -ge 17 ]] \
   && [[ "$SERVER_VER_NUM" =~ ^[0-9]+$ ]] && [[ "$SERVER_VER_NUM" -lt 170000 ]]; then
  echo "[restore] Detected pg_restore ${CLIENT_MAJOR} -> PostgreSQL server_version_num=${SERVER_VER_NUM}; filtering PG17+ transaction_timeout GUC."
  pg_restore \
    --clean \
    --if-exists \
    --no-owner \
    --no-privileges \
    --file=- \
    "$DUMP_FILE" \
    | sed '/^SET transaction_timeout =/d' \
    | psql --single-transaction -v ON_ERROR_STOP=1 --dbname="$TARGET_URL" >/dev/null
else
  pg_restore \
    --clean \
    --if-exists \
    --no-owner \
    --no-privileges \
    --single-transaction \
    --exit-on-error \
    --dbname="$TARGET_URL" \
    "$DUMP_FILE"
fi

echo "[restore] Restore succeeded cleanly (${DOMAIN:-default})."
