#!/usr/bin/env bash
# CodeNexus Automated PostgreSQL Logical Backup Script
# Usage:
#   # Single-database mode (default / legacy compatible):
#   CODENEXUS_DATABASE_URL="postgres://..." ./scripts/backup_postgres.sh [backup_dir]
#
#   # 4-database logical cluster mode (backs up core, community, learning, teaching):
#   CODENEXUS_DATABASE_URL="postgres://.../codenexus_core" \
#   CODENEXUS_COMMUNITY_DATABASE_URL="postgres://.../codenexus_community" \
#   CODENEXUS_LEARNING_DATABASE_URL="postgres://.../codenexus_learning" \
#   CODENEXUS_TEACHING_DATABASE_URL="postgres://.../codenexus_teaching" \
#   ./scripts/backup_postgres.sh --all-domains [backup_dir]
#
#   # Independent single-domain backup:
#   CODENEXUS_TEACHING_DATABASE_URL="postgres://.../codenexus_teaching" \
#   ./scripts/backup_postgres.sh --domain teaching [backup_dir]
#
# Environment:
#   CODENEXUS_DATABASE_URL            Core / single-DB PostgreSQL URI
#   CODENEXUS_COMMUNITY_DATABASE_URL  Community logical DB URI (for --all-domains / --domain community)
#   CODENEXUS_LEARNING_DATABASE_URL   Learning logical DB URI (for --all-domains / --domain learning)
#   CODENEXUS_TEACHING_DATABASE_URL   Teaching logical DB URI (for --all-domains / --domain teaching)
#   CODENEXUS_BACKUP_DIR              Output directory (default: ./backups/postgres)
#   CODENEXUS_BACKUP_RETENTION_DAYS   Days to keep historical dumps (default: 14)

set -euo pipefail
umask 077

MODE="single"
SINGLE_DOMAIN=""
POSITIONAL=()

while [[ $# -gt 0 ]]; do
  case "$1" in
    --all-domains)
      MODE="all"
      shift
      ;;
    --domain)
      if [[ $# -lt 2 ]]; then
        echo "ERROR: --domain requires one of: core, community, learning, teaching" >&2
        exit 1
      fi
      MODE="domain"
      SINGLE_DOMAIN="$2"
      shift 2
      ;;
    -h|--help)
      sed -n '2,23p' "$0"
      exit 0
      ;;
    --*)
      echo "ERROR: Unrecognized flag: $1" >&2
      exit 1
      ;;
    *)
      POSITIONAL+=("$1")
      shift
      ;;
  esac
done

BACKUP_DIR="${POSITIONAL[0]:-${CODENEXUS_BACKUP_DIR:-./backups/postgres}}"
RETENTION_DAYS="${CODENEXUS_BACKUP_RETENTION_DAYS:-14}"

if ! [[ "$RETENTION_DAYS" =~ ^[0-9]+$ ]] || [[ "$RETENTION_DAYS" -lt 1 ]]; then
  echo "ERROR: CODENEXUS_BACKUP_RETENTION_DAYS must be a positive integer." >&2
  exit 1
fi

command -v pg_dump >/dev/null 2>&1 || { echo "ERROR: pg_dump not found in PATH." >&2; exit 1; }
command -v pg_restore >/dev/null 2>&1 || { echo "ERROR: pg_restore not found in PATH." >&2; exit 1; }

if command -v shasum >/dev/null 2>&1; then
  SHA_CMD="shasum"
elif command -v sha256sum >/dev/null 2>&1; then
  SHA_CMD="sha256sum"
else
  echo "ERROR: neither shasum nor sha256sum found in PATH." >&2
  exit 1
fi

domain_url() {
  case "$1" in
    core) printf '%s' "${CODENEXUS_DATABASE_URL:-}" ;;
    community) printf '%s' "${CODENEXUS_COMMUNITY_DATABASE_URL:-}" ;;
    learning) printf '%s' "${CODENEXUS_LEARNING_DATABASE_URL:-}" ;;
    teaching) printf '%s' "${CODENEXUS_TEACHING_DATABASE_URL:-}" ;;
    *)
      echo "ERROR: Unsupported domain '$1'. Must be core, community, learning, or teaching." >&2
      exit 1
      ;;
  esac
}

domain_env_name() {
  case "$1" in
    core) printf 'CODENEXUS_DATABASE_URL' ;;
    community) printf 'CODENEXUS_COMMUNITY_DATABASE_URL' ;;
    learning) printf 'CODENEXUS_LEARNING_DATABASE_URL' ;;
    teaching) printf 'CODENEXUS_TEACHING_DATABASE_URL' ;;
  esac
}

mkdir -p "$BACKUP_DIR"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
TMP_FILES=()

cleanup() {
  for f in "${TMP_FILES[@]:-}"; do
    [[ -n "$f" ]] && rm -f "$f"
  done
}
trap cleanup EXIT

dump_one() {
  local label="$1"
  local url="$2"
  local latest_file="$3"
  local manifest_file="${4:-}"

  local base_name="codenexus-${label}-${STAMP}"
  if [[ "$label" == "single" ]]; then
    base_name="codenexus-${STAMP}"
  fi
  local tmp_dump="${BACKUP_DIR}/.${base_name}.dump.tmp"
  local final_dump="${BACKUP_DIR}/${base_name}.dump"
  local sha_file="${final_dump}.sha256"
  TMP_FILES+=("$tmp_dump")

  echo "[backup] Starting pg_dump (${label}) -> ${final_dump}"
  pg_dump \
    --format=custom \
    --compress=6 \
    --no-owner \
    --no-privileges \
    --file="$tmp_dump" \
    "$url"

  echo "[backup] Verifying archive table-of-contents via pg_restore --list (${label})"
  pg_restore --list "$tmp_dump" >/dev/null

  mv "$tmp_dump" "$final_dump"

  if [[ "$SHA_CMD" == "shasum" ]]; then
    (cd "$BACKUP_DIR" && shasum -a 256 "$(basename "$final_dump")" > "$(basename "$sha_file")")
  else
    (cd "$BACKUP_DIR" && sha256sum "$(basename "$final_dump")" > "$(basename "$sha_file")")
  fi

  printf '%s\n' "$(basename "$final_dump")" > "${BACKUP_DIR}/${latest_file}"
  local size_bytes
  size_bytes="$(wc -c < "$final_dump" | tr -d ' ')"
  local digest
  digest="$(awk '{print $1}' "$sha_file")"
  if [[ -n "$manifest_file" ]]; then
    printf '%s\t%s\t%s\t%s\n' "$label" "$(basename "$final_dump")" "$size_bytes" "$digest" >> "$manifest_file"
  fi
  echo "[backup] Completed (${label}): ${final_dump} (${size_bytes} bytes, retention=${RETENTION_DAYS}d)"
}

if [[ "$MODE" == "single" ]]; then
  if [[ -z "${CODENEXUS_DATABASE_URL:-}" ]]; then
    echo "ERROR: CODENEXUS_DATABASE_URL is not set." >&2
    exit 1
  fi
  dump_one "single" "$CODENEXUS_DATABASE_URL" "LATEST"
elif [[ "$MODE" == "domain" ]]; then
  URL="$(domain_url "$SINGLE_DOMAIN")"
  if [[ -z "$URL" ]]; then
    echo "ERROR: $(domain_env_name "$SINGLE_DOMAIN") is not set for --domain ${SINGLE_DOMAIN}." >&2
    exit 1
  fi
  dump_one "$SINGLE_DOMAIN" "$URL" "LATEST-${SINGLE_DOMAIN}"
elif [[ "$MODE" == "all" ]]; then
  for d in core community learning teaching; do
    if [[ -z "$(domain_url "$d")" ]]; then
      echo "ERROR: $(domain_env_name "$d") is required for --all-domains backup." >&2
      exit 1
    fi
  done
  MANIFEST="${BACKUP_DIR}/MANIFEST-${STAMP}.txt"
  printf '# domain\tfile\tbytes\tsha256\n' > "$MANIFEST"
  for d in core community learning teaching; do
    dump_one "$d" "$(domain_url "$d")" "LATEST-${d}" "$MANIFEST"
  done
  cp "${BACKUP_DIR}/LATEST-core" "${BACKUP_DIR}/LATEST"
  echo "[backup] Cluster manifest written: ${MANIFEST}"
fi

# Prune backups older than RETENTION_DAYS
find "$BACKUP_DIR" -maxdepth 1 -type f \( -name 'codenexus-*.dump' -o -name 'codenexus-*.dump.sha256' -o -name 'MANIFEST-*.txt' \) \
  -mtime +"$RETENTION_DAYS" -delete
