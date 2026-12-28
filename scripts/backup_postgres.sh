#!/usr/bin/env bash
# CodeNexus Automated PostgreSQL Logical Backup Script
# Usage:
#   CODENEXUS_DATABASE_URL="postgres://..." ./scripts/backup_postgres.sh [backup_dir]
# Environment:
#   CODENEXUS_DATABASE_URL          Required PostgreSQL connection URI
#   CODENEXUS_BACKUP_DIR            Output directory (default: ./backups/postgres)
#   CODENEXUS_BACKUP_RETENTION_DAYS Days to keep historical dumps (default: 14)

set -euo pipefail
umask 077

if [[ -z "${CODENEXUS_DATABASE_URL:-}" ]]; then
  echo "ERROR: CODENEXUS_DATABASE_URL is not set." >&2
  exit 1
fi

BACKUP_DIR="${1:-${CODENEXUS_BACKUP_DIR:-./backups/postgres}}"
RETENTION_DAYS="${CODENEXUS_BACKUP_RETENTION_DAYS:-14}"

if ! [[ "$RETENTION_DAYS" =~ ^[0-9]+$ ]] || [[ "$RETENTION_DAYS" -lt 1 ]]; then
  echo "ERROR: CODENEXUS_BACKUP_RETENTION_DAYS must be a positive integer." >&2
  exit 1
fi

command -v pg_dump >/dev/null 2>&1 || { echo "ERROR: pg_dump not found in PATH." >&2; exit 1; }
command -v pg_restore >/dev/null 2>&1 || { echo "ERROR: pg_restore not found in PATH." >&2; exit 1; }

mkdir -p "$BACKUP_DIR"

STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
BASE_NAME="codenexus-${STAMP}"
TMP_DUMP="${BACKUP_DIR}/.${BASE_NAME}.dump.tmp"
FINAL_DUMP="${BACKUP_DIR}/${BASE_NAME}.dump"
SHA_FILE="${FINAL_DUMP}.sha256"

cleanup() {
  rm -f "$TMP_DUMP"
}
trap cleanup EXIT

echo "[backup] Starting pg_dump -> ${FINAL_DUMP}"
pg_dump \
  --format=custom \
  --compress=6 \
  --no-owner \
  --no-privileges \
  --file="$TMP_DUMP" \
  "$CODENEXUS_DATABASE_URL"

echo "[backup] Verifying archive table-of-contents via pg_restore --list"
pg_restore --list "$TMP_DUMP" >/dev/null

mv "$TMP_DUMP" "$FINAL_DUMP"

if command -v shasum >/dev/null 2>&1; then
  (cd "$BACKUP_DIR" && shasum -a 256 "$(basename "$FINAL_DUMP")" > "$(basename "$SHA_FILE")")
elif command -v sha256sum >/dev/null 2>&1; then
  (cd "$BACKUP_DIR" && sha256sum "$(basename "$FINAL_DUMP")" > "$(basename "$SHA_FILE")")
else
  echo "ERROR: neither shasum nor sha256sum found in PATH." >&2
  exit 1
fi

printf '%s\n' "$(basename "$FINAL_DUMP")" > "${BACKUP_DIR}/LATEST"

# Prune backups older than RETENTION_DAYS
find "$BACKUP_DIR" -maxdepth 1 -type f \( -name 'codenexus-*.dump' -o -name 'codenexus-*.dump.sha256' \) \
  -mtime +"$RETENTION_DAYS" -delete

SIZE_BYTES="$(wc -c < "$FINAL_DUMP" | tr -d ' ')"
echo "[backup] Completed: ${FINAL_DUMP} (${SIZE_BYTES} bytes, retention=${RETENTION_DAYS}d)"
