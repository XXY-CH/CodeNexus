# PostgreSQL Backup & Recovery Runbook

CodeNexus stores all accounts, rosters, problems, testdata, media assets, submissions, standings, and compliance audit logs in PostgreSQL.

## Automated Backup (`scripts/backup_postgres.sh`)

```bash
chmod +x scripts/backup_postgres.sh scripts/restore_postgres.sh
CODENEXUS_DATABASE_URL="postgres://codenexus:secret@127.0.0.1:5432/codenexus" \
CODENEXUS_BACKUP_DIR="/var/backups/codenexus" \
CODENEXUS_BACKUP_RETENTION_DAYS=14 \
  ./scripts/backup_postgres.sh
```

What it guarantees:
- Uses `pg_dump --format=custom --compress=6 --no-owner --no-privileges` for compact, portable logical backups.
- Writes with `umask 077` (owner-readable only) and atomic temporary-file swap.
- Verifies every archive via `pg_restore --list` before publishing.
- Emits `<dump>.sha256` integrity checksums and updates `LATEST`.
- Automatically prunes dumps older than `CODENEXUS_BACKUP_RETENTION_DAYS` (default `14`).

## Scheduling Examples

### Linux (`cron`)

```cron
# Daily backup at 03:15 UTC
15 3 * * * CODENEXUS_DATABASE_URL='postgres://...' CODENEXUS_BACKUP_DIR='/var/backups/codenexus' /opt/codenexus/scripts/backup_postgres.sh >> /var/log/codenexus-backup.log 2>&1
```

### Linux (`systemd` Timer)

Create `/etc/systemd/system/codenexus-backup.service` and `.timer`:

```ini
[Unit]
Description=CodeNexus PostgreSQL Daily Backup

[Service]
Type=oneshot
EnvironmentFile=/etc/codenexus/backup.env
ExecStart=/opt/codenexus/scripts/backup_postgres.sh
```

```ini
[Unit]
Description=Run CodeNexus PostgreSQL Backup Daily

[Timer]
OnCalendar=*-*-* 03:15:00 UTC
Persistent=true

[Install]
WantedBy=timers.target
```

### macOS (`launchd`)

Save a plist in `~/Library/LaunchAgents/org.codenexus.pgbackup.plist` targeting `/path/to/scripts/backup_postgres.sh` with `StartCalendarInterval` (`Hour: 3, Minute: 15`) and `EnvironmentVariables` holding `CODENEXUS_DATABASE_URL` and `CODENEXUS_BACKUP_DIR`.

## Verification & Restore (`scripts/restore_postgres.sh`)

1. **Non-destructive verification (recommended monthly recovery drill):**
   ```bash
   ./scripts/restore_postgres.sh /var/backups/codenexus/codenexus-20261228T031500Z.dump --dry-run
   ```
2. **Full transactional restore (stop `codenexus-web` / `codenexus-worker` first):**
   ```bash
   CODENEXUS_DATABASE_URL="postgres://codenexus:secret@127.0.0.1:5432/codenexus" \
     ./scripts/restore_postgres.sh /var/backups/codenexus/codenexus-20261228T031500Z.dump --yes
   ```
3. Run `codenexus-init` after restore to verify schema readiness, then restart services.
