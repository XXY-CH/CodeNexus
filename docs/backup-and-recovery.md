# PostgreSQL Backup & Recovery Runbook

CodeNexus stores all accounts, rosters, problems, testdata, media assets, submissions, standings, and compliance audit logs in PostgreSQL.

## Upgrading to v2.0.2

Core migration 12 stores `time_policy` on problem drafts and immutable revisions. Existing rows use `uniform`. Before upgrading, pause writers, let active judgments finish, and record the outbox and stream offsets. Save the Compose project name, enabled profiles, volumes, original credentials, session pepper and the previous judge toolchain alongside the protected recovery record.

Run the appropriate initializer below, then replace the Worker and Samples binaries and their `cn-supervisor` together. Verify the last row of `codenexus_v2_schema_migrations` is `12 | language_time_policy`. Check an existing problem and run a known submission before reopening traffic. For rollback, restore the pre-upgrade snapshot into a separate database, switch back to the matching services and toolchain, and reconcile later writes and events. [Upgrade procedure](v2.0.0-refactor.md)

## Automated Backup (`scripts/backup_postgres.sh`)

Install Python 3, `pg_dump`, `pg_restore`, `psql` and either `shasum` or `sha256sum`. Keep `scripts/postgres_client.py` alongside the two shell scripts. Configure PostgreSQL URIs through a private environment file or a secret manager. The helper moves URI credentials into the individual client process environment. Use a dedicated OS account. For encrypted client keys, configure a libpq service profile and omit `sslpassword` from the URI.

Set `CODENEXUS_DATABASE_URL` for the shared or Core database. For a cluster, also set `CODENEXUS_COMMUNITY_DATABASE_URL`, `CODENEXUS_LEARNING_DATABASE_URL` and `CODENEXUS_TEACHING_DATABASE_URL`. Keep backups on encrypted storage with owner-only access. The archives contain sensitive account records, submissions and private messages.

```bash
export CODENEXUS_BACKUP_DIR=/var/backups/codenexus
export CODENEXUS_BACKUP_RETENTION_DAYS=14

# Select the command for your deployment.
./scripts/backup_postgres.sh
./scripts/backup_postgres.sh --all-domains
./scripts/backup_postgres.sh --domain teaching
```

Each job stages custom-format dumps with owner and ACL information omitted, checks their tables of contents, and computes SHA-256 checksums before updating `LATEST` pointers. For a four-domain run, select all four files from the same `MANIFEST-*.txt`. The four snapshots are taken sequentially. Quiesce writes and drain the outboxes first when a common recovery point is required. Keep an independently protected copy of the manifest and checksums. Retention defaults to 14 days.

## Scheduling Examples

### Linux (`cron`)

Use a mode-0600 shell file with exported variables for this example.

```cron
# Daily backup at 03:15 UTC
15 3 * * * cd /opt/codenexus && . /etc/codenexus/backup.env && ./scripts/backup_postgres.sh >> /var/log/codenexus-backup.log 2>&1
```

### Linux (`systemd` Timer)

Create the following service and timer under `/etc/systemd/system`.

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

1. Stop the affected writers. Select a trusted archive and verify its checksum against the protected manifest. A dry run checks archive structure and any accompanying checksum. Applying a restore requires a matching `.sha256` sidecar. For older external dumps, supply the checksum from the trusted backup record.
2. Point the appropriate URI at an isolated recovery database and confirm the database name. `--yes` cleans and replaces matching objects in a single transaction. A named domain archive must match `--domain`. With PostgreSQL 17+ tools and an older server, provide enough private temporary space in `TMPDIR` for the decoded SQL. The script fully decodes the archive before executing SQL and removes the temporary file on exit.

   ```bash
   cd /var/backups/codenexus
   dump=$(cat LATEST-teaching)
   /opt/codenexus/scripts/restore_postgres.sh --domain teaching "$dump" --dry-run
   /opt/codenexus/scripts/restore_postgres.sh --domain teaching "$dump" --yes
   ```

3. Provision the service roles and rerun the corresponding initializer as the migration owner. A shared database uses `codenexus-init`. A dedicated Core database uses `codenexus-init --core-only`. Community, Learning and Teaching each use their own `--migrate` command. Initialization reapplies the runtime ACLs omitted from the dump. Check service logins and data counts before resuming traffic.

## Deployment boundaries

- `--core-only` requires a dedicated database. It refuses pre-existing domain tables, including empty ones. To split a shared site, preserve the source and migrate its data into separate databases before switching services.
- Compose uses the database owner for provisioning and disables the legacy `codenexus_admin` login. Nine runtime accounts use scoped grants. Standalone domain databases restrict default connections and temporary objects. Explicitly grant access to separate backup or monitoring roles if needed.
- The application uses `NoTls`. Use a loopback TLS proxy or tunnel to reach a remote database. The local Compose stack explicitly permits plaintext traffic on its private network.
