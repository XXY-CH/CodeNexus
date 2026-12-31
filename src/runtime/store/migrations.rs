const ELIGIBILITY: &str = include_str!("contest/eligibility.sql");

const BASELINE: &[&str] = &[
    include_str!("../schema.sql"),
    include_str!("judge_cases.sql"),
    include_str!("judge_languages.sql"),
    include_str!("../contest_scoreboard.sql"),
    include_str!("../accounts.sql"),
    include_str!("../school.sql"),
    include_str!("homework.sql"),
    ELIGIBILITY,
    include_str!("catalog/authoring.sql"),
    include_str!("catalog/problem_similarity.sql"),
    include_str!("legacy_history.sql"),
    include_str!("../operations.sql"),
    include_str!("collections.sql"),
    include_str!("practice_evidence.sql"),
    include_str!("practice_rankings.sql"),
    include_str!("contest_ratings.sql"),
    include_str!("api_keys.sql"),
    include_str!("problem_codes.sql"),
    include_str!("clarifications.sql"),
    include_str!("community.sql"),
    include_str!("announcements.sql"),
    include_str!("virtual_contests.sql"),
    include_str!("teaching_workflow.sql"),
    include_str!("practice_experience.sql"),
    include_str!("collaboration.sql"),
    include_str!("contest_advanced.sql"),
    include_str!("site_policy.sql"),
    include_str!("tracks.sql"),
];

const SERVICE_GRANTS: &str = include_str!("service_role_grants.sql");
const CORE_GRANTS: &str = include_str!("core_runtime_roles.sql");
const OWNERSHIP_GRANTS: &str = include_str!("strict_table_ownership.sql");
const DOMAIN_GRANTS: &str = include_str!("logical_domain_grants.sql");

// Append only. The one-based position is the persisted schema version.
const MIGRATIONS: &[(&str, &[&str])] = &[
    ("baseline", BASELINE),
    ("outbox", &[include_str!("outbox.sql")]),
    ("draft_languages", &[include_str!("draft_languages.sql")]),
    ("first_login", &[include_str!("first_login.sql")]),
    ("ai_quota", &[include_str!("ai_quota.sql")]),
    (
        "learning_judgments",
        &[include_str!("learning_judgments.sql")],
    ),
    ("service_database_roles", &[SERVICE_GRANTS]),
    ("core_runtime_roles", &[CORE_GRANTS]),
    (
        "strict_table_ownership",
        &[include_str!("notification_outbox.sql"), OWNERSHIP_GRANTS],
    ),
    (
        "logical_domain_isolation",
        &[include_str!("logical_domain_isolation.sql"), DOMAIN_GRANTS],
    ),
    ("judge_wakeup", &[include_str!("judge_wakeup.sql")]),
    (
        "language_time_policy",
        &[include_str!("language_time_policy.sql")],
    ),
];

const SINGLE_DB_DOMAIN_SCHEMAS: &[&str] = &[
    include_str!("../../../crates/community/src/migrations.sql"),
    include_str!("../../../crates/learning/src/migrations.sql"),
    include_str!("../../../crates/teaching/src/migrations.sql"),
    include_str!("single_db_projection_backfill.sql"),
];

// A fresh Core database uses the shared baseline. Only discard objects that
// this transaction created. Splitting an existing site requires data migration.
const DOMAIN_VIEW: &str = "public.codenexus_v2_learning_results";
const DOMAIN_TABLES: &[&str] = &[
    "public.codenexus_v2_announcements",
    "public.codenexus_v2_content_reports",
    "public.codenexus_v2_direct_messages",
    "public.codenexus_v2_notifications",
    "public.codenexus_v2_problem_discussions",
    "public.codenexus_v2_study_group_lists",
    "public.codenexus_v2_study_group_members",
    "public.codenexus_v2_study_groups",
    "public.codenexus_v2_user_follows",
    "public.codenexus_v2_saved_problems",
    "public.codenexus_v2_personal_lists",
    "public.codenexus_v2_track_stages",
    "public.codenexus_v2_training_tracks",
    "public.codenexus_v2_wrong_book",
    "public.codenexus_v2_learning_judgments",
    "public.codenexus_v2_code_annotations",
    "public.codenexus_v2_assignment_revisions",
    "public.codenexus_v2_assignment_extensions",
    "public.codenexus_v2_grade_appeals",
    "public.codenexus_v2_assignments",
    "public.codenexus_v2_homework",
    "public.codenexus_v2_school_rosters",
    "public.codenexus_v2_class_tiers",
];

// Store::init holds the transaction-scoped advisory lock through commit.
pub(super) fn apply(tx: &mut postgres::Transaction<'_>) -> super::Result<()> {
    apply_with_mode(tx, false)
}

/// Apply Core-only migrations for a dedicated `codenexus_core` logical database
/// (zero Community, Learning, or Teaching owned base tables exist in this DB).
pub(super) fn apply_core_only(tx: &mut postgres::Transaction<'_>) -> super::Result<()> {
    let existing = tx.query_opt(
        "SELECT name FROM unnest($1::text[]) AS objects(name)
         WHERE to_regclass(name) IS NOT NULL LIMIT 1",
        &[&[DOMAIN_TABLES, &[DOMAIN_VIEW]].concat()],
    )?;
    if let Some(row) = existing {
        let name: &str = row.get(0);
        return Err(format!(
            "--core-only requires a dedicated Core database, found {name}. Use a new database and migrate domain data separately."
        ).into());
    }
    apply_with_mode(tx, true)
}

fn apply_with_mode(tx: &mut postgres::Transaction<'_>, core_only: bool) -> super::Result<()> {
    let history_table: bool = tx
        .query_one(
            "SELECT to_regclass('public.codenexus_v2_schema_migrations') IS NOT NULL",
            &[],
        )?
        .try_get(0)?;
    if !history_table {
        tx.batch_execute(
            "CREATE TABLE public.codenexus_v2_schema_migrations (
            version bigint PRIMARY KEY CHECK (version > 0),
            name text NOT NULL,
            applied_at timestamptz NOT NULL DEFAULT now()
        )",
        )?;
    }
    let history = tx.query(
        "SELECT version, name FROM public.codenexus_v2_schema_migrations ORDER BY version",
        &[],
    )?;
    for (index, row) in history.iter().enumerate() {
        let version: i64 = row.try_get(0)?;
        let name: &str = row.try_get(1)?;
        if version > MIGRATIONS.len() as i64 {
            return Err(format!("unsupported schema version {version}").into());
        }
        let expected = index as i64 + 1;
        if version != expected {
            return Err(
                format!("schema migration gap: expected {expected}, found {version}").into(),
            );
        }
        if name != MIGRATIONS[index].0 {
            return Err(format!("unexpected migration name for schema version {version}").into());
        }
    }

    // A restored legacy contest snapshot can predate the invitation flag even
    // when the database already has a baseline. Reuse its guarded backfill.
    if !history.is_empty() {
        let has_flag: bool = tx
            .query_one(
                "SELECT EXISTS (SELECT FROM pg_catalog.pg_attribute
             WHERE attrelid = 'public.codenexus_v2_contest_eligible_students'::regclass
               AND attname = 'invitation_pending' AND NOT attisdropped)",
                &[],
            )?
            .try_get(0)?;
        if !has_flag {
            tx.batch_execute(ELIGIBILITY)?;
        }
    }

    let applied_new = history.len() < MIGRATIONS.len();
    // Workers use init to check the schema. Only the migration owner can
    // reconcile grants or change trigger definitions on an up-to-date store.
    if !applied_new
        && !tx
            .query_one(
                "SELECT pg_has_role(relowner, 'USAGE') FROM pg_catalog.pg_class
             WHERE oid = 'public.codenexus_v2_schema_migrations'::regclass",
                &[],
            )?
            .get::<_, bool>(0)
    {
        return Ok(());
    }
    for (index, &(name, scripts)) in MIGRATIONS.iter().enumerate().skip(history.len()) {
        for script in scripts {
            tx.batch_execute(script)?;
        }
        let version = index as i64 + 1;
        tx.execute(
            "INSERT INTO public.codenexus_v2_schema_migrations (version, name) VALUES ($1, $2)",
            &[&version, &name],
        )?;
    }
    if core_only && applied_new {
        tx.batch_execute(&format!(
            "DROP VIEW IF EXISTS {DOMAIN_VIEW} CASCADE;
             DROP TABLE IF EXISTS {} CASCADE;",
            DOMAIN_TABLES.join(", ")
        ))?;
    }
    let is_colocated_single_db: bool = tx
        .query_one(
            "SELECT to_regclass('public.codenexus_v2_notifications') IS NOT NULL",
            &[],
        )?
        .get(0);
    if is_colocated_single_db
        && (applied_new
            || tx
                .query_one(
                    "SELECT to_regclass('public.codenexus_v2_community_proj_accounts') IS NULL",
                    &[],
                )?
                .get::<_, bool>(0))
    {
        for script in SINGLE_DB_DOMAIN_SCHEMAS {
            tx.batch_execute(script)?;
        }
    }
    // Portable dumps retain migration history but omit ACLs. Reconcile the same
    // grant scripts on restart, in one transaction, after all tables exist.
    if !history.is_empty() {
        for script in [SERVICE_GRANTS, CORE_GRANTS, OWNERSHIP_GRANTS, DOMAIN_GRANTS] {
            tx.batch_execute(script)?;
        }
    }
    tx.batch_execute(include_str!("runtime_access.sql"))?;
    if is_colocated_single_db {
        tx.batch_execute(include_str!("single_db_grants.sql"))?;
    } else {
        tx.batch_execute(include_str!("core_only_access.sql"))?;
    }
    super::secure_outbox_triggers(tx)
}
