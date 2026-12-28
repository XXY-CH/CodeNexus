#!/usr/bin/env bash
# CodeNexus PostgreSQL Verified Restore Script
# Usage:
#   CODENEXUS_DATABASE_URL="postgres://..." ./scripts/restore_postgres.sh <dump_file> [--dry-run | --yes]
# Notes:
#   - Verifies accompanying <dump_file>.sha256 checksum if present.
#   - --dry-run inspects and verifies the dump via pg_restore --list without modifying the DB.
#   - --yes performs an atomic clean restore into CODENEXUS_DATABASE_URL.

set -euo pipefail

if [[ $# -lt 1 ]]; then
  echo "Usage: CODENEXUS_DATABASE_URL=... $0 <dump_file> [--dry-run | --yes]" >&2
  exit 1
fi

DUMP_FILE="$1"
MODE="${2:---dry-run}"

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
  echo "[restore] Dry-run complete. Re-run with --yes to restore into CODENEXUS_DATABASE_URL."
  exit 0
fi

if [[ "$MODE" != "--yes" ]]; then
  echo "ERROR: Unrecognized flag '${MODE}'. Pass --dry-run or --yes." >&2
  exit 1
fi

if [[ -z "${CODENEXUS_DATABASE_URL:-}" ]]; then
  echo "ERROR: CODENEXUS_DATABASE_URL is required for --yes restore." >&2
  exit 1
fi

echo "[restore] Restoring ${DUMP_FILE} into target database (single transaction, clean objects)..."
pg_restore \
  --clean \
  --if-exists \
  --no-owner \
  --no-privileges \
  --single-transaction \
  --exit-on-error \
  --dbname="$CODENEXUS_DATABASE_URL" \
  "$DUMP_FILE"

echo "[restore] Restore succeeded cleanly."
