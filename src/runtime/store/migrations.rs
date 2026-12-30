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
    (
        "service_database_roles",
        &[include_str!("service_role_grants.sql")],
    ),
    (
        "core_runtime_roles",
        &[include_str!("core_runtime_roles.sql")],
    ),
    (
        "strict_table_ownership",
        &[include_str!("strict_table_ownership.sql")],
    ),
];

// Store::init holds the transaction-scoped advisory lock through commit.
pub(super) fn apply(tx: &mut postgres::Transaction<'_>) -> super::Result<()> {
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
    Ok(())
}
