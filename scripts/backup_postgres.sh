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
      case "$2" in
        core|community|learning|teaching) ;;
        *) echo "ERROR: Unsupported domain '$2'." >&2; exit 1 ;;
      esac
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

domain_env_name() {
  case "$1" in
    single|core) printf 'CODENEXUS_DATABASE_URL' ;;
    community) printf 'CODENEXUS_COMMUNITY_DATABASE_URL' ;;
    learning) printf 'CODENEXUS_LEARNING_DATABASE_URL' ;;
    teaching) printf 'CODENEXUS_TEACHING_DATABASE_URL' ;;
    *) echo "ERROR: Unsupported domain '$1'." >&2; exit 1 ;;
  esac
}

CLIENT="$(dirname "$0")/postgres_client.py"
case "$MODE" in
  single) DOMAINS=(single) ;;
  domain) DOMAINS=("$SINGLE_DOMAIN") ;;
  all) DOMAINS=(core community learning teaching) ;;
esac
for d in "${DOMAINS[@]}"; do
  variable="$(domain_env_name "$d")"
  if [[ -z "${!variable:-}" ]]; then
    echo "ERROR: $variable is required for $d backup." >&2
    exit 1
  fi
done

mkdir -p "$BACKUP_DIR"
STAGE="$(mktemp -d "$BACKUP_DIR/.backup.XXXXXXXX")"
trap 'rm -f "$STAGE"/*; rmdir "$STAGE"' EXIT
STAMP="$(date -u +%Y%m%dT%H%M%SZ)-${STAGE##*.}"
MANIFEST="MANIFEST-${STAMP}.txt"
if [[ "$MODE" == all ]]; then
  printf '# domain\tfile\tbytes\tsha256\n' > "$STAGE/$MANIFEST"
fi

dump_one() {
  local label="$1" variable archive latest size digest
  variable="$(domain_env_name "$label")"
  archive="codenexus-${label}-${STAMP}.dump"
  latest="LATEST-${label}"
  if [[ "$label" == single ]]; then
    archive="codenexus-${STAMP}.dump"
    latest="LATEST"
  fi

  echo "[backup] Starting pg_dump ($label)"
  python3 "$CLIENT" "$variable" pg_dump \
    --format=custom --compress=6 --no-owner --no-privileges --file="$STAGE/$archive"
  pg_restore --list "$STAGE/$archive" >/dev/null
  if [[ "$SHA_CMD" == shasum ]]; then
    (cd "$STAGE" && shasum -a 256 "$archive" > "$archive.sha256")
  else
    (cd "$STAGE" && sha256sum "$archive" > "$archive.sha256")
  fi
  printf '%s\n' "$archive" > "$STAGE/$latest"
  size="$(wc -c < "$STAGE/$archive" | tr -d ' ')"
  if [[ "$MODE" == all ]]; then
    digest="$(awk '{print $1}' "$STAGE/$archive.sha256")"
    printf '%s\t%s\t%s\t%s\n' "$label" "$archive" "$size" "$digest" >> "$STAGE/$MANIFEST"
  fi
  echo "[backup] Verified $archive ($size bytes)"
}

# Keep the previous recovery points until every requested dump has succeeded.
for d in "${DOMAINS[@]}"; do
  dump_one "$d"
done
mv "$STAGE"/*.dump "$STAGE"/*.sha256 "$BACKUP_DIR/"
if [[ "$MODE" == all ]]; then
  cp "$STAGE/LATEST-core" "$STAGE/LATEST"
  mv "$STAGE/$MANIFEST" "$BACKUP_DIR/"
  echo "[backup] Cluster manifest written: $BACKUP_DIR/$MANIFEST"
fi
mv "$STAGE"/LATEST* "$BACKUP_DIR/"

# Prune backups older than RETENTION_DAYS
find "$BACKUP_DIR" -maxdepth 1 -type f \( -name 'codenexus-*.dump' -o -name 'codenexus-*.dump.sha256' -o -name 'MANIFEST-*.txt' \) \
  -mtime +"$RETENTION_DAYS" -delete
