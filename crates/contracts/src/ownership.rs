//! Single-writer table ownership registry for the shared PostgreSQL database.
//!
//! CodeNexus intentionally keeps a single PostgreSQL cluster for school-OJ
//! operational simplicity, while enforcing strict single-writer data ownership
//! at three layers:
//! 1. This authoritative manifest (`TABLE_OWNERSHIP`).
//! 2. Static SQL write gates in `scripts/check_static_gates.py`.
//! 3. PostgreSQL role-level grants (`strict_table_ownership.sql`, migration 9)
//!    verified by `tests/service_database_roles.rs`.

use serde::{Deserialize, Serialize};

/// The unique business domain that owns writes to a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableOwner {
    Core,
    Samples,
    Community,
    Learning,
    Teaching,
    Events,
}

impl TableOwner {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Samples => "samples",
            Self::Community => "community",
            Self::Learning => "learning",
            Self::Teaching => "teaching",
            Self::Events => "events",
        }
    }

    /// Primary least-privilege PostgreSQL role for this domain.
    pub const fn primary_role(self) -> &'static str {
        match self {
            Self::Core => "codenexus_core",
            Self::Samples => "codenexus_samples",
            Self::Community => "codenexus_community",
            Self::Learning => "codenexus_learning",
            Self::Teaching => "codenexus_teaching",
            Self::Events => "codenexus_events",
        }
    }
}

/// Ownership classification for every `public.codenexus_v2_*` base table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableKind {
    /// Strict single-writer table owned by exactly one domain.
    Owned(TableOwner),
    /// Append-only cross-domain handoff queue (producers INSERT; consumers drain/relay).
    OutboxQueue {
        producers: &'static [TableOwner],
        consumers: &'static [TableOwner],
    },
}

/// Exhaustive ownership table for all 129 `public.codenexus_v2_*` base tables
/// across the 4 logical domain databases (`codenexus_core`, `codenexus_community`,
/// `codenexus_learning`, `codenexus_teaching`).
pub const TABLE_OWNERSHIP: &[(&str, TableKind)] = &[
    // ── Core OJ Kernel (48 tables) ─────────────────────────────────────────
    ("codenexus_v2_accounts", TableKind::Owned(TableOwner::Core)),
    ("codenexus_v2_ai_quota", TableKind::Owned(TableOwner::Core)),
    (
        "codenexus_v2_api_key_audit",
        TableKind::Owned(TableOwner::Core),
    ),
    ("codenexus_v2_api_keys", TableKind::Owned(TableOwner::Core)),
    (
        "codenexus_v2_code_drafts",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_code_templates",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_compile_diagnostics",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_appeals",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_clarifications",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_eligible_students",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_hack_cases",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_hacks",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_problems",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_rating_history",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_rating_runs",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_ratings",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_registrations",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_team_members",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_contest_teams",
        TableKind::Owned(TableOwner::Core),
    ),
    ("codenexus_v2_contests", TableKind::Owned(TableOwner::Core)),
    (
        "codenexus_v2_correction_attempts",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_correction_requests",
        TableKind::Owned(TableOwner::Core),
    ),
    ("codenexus_v2_cpp_tasks", TableKind::Owned(TableOwner::Core)),
    (
        "codenexus_v2_judge_cases",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_judge_corrections",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_judge_details",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_judge_faults",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_judge_languages",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_legacy_problem_grants",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_legacy_receipts",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_media_assets",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_practice_ranking_names",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_problem_authors",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_problem_drafts",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_problem_references",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_problem_sequences",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_problem_statements",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_problem_versions",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_public_catalog",
        TableKind::Owned(TableOwner::Core),
    ),
    ("codenexus_v2_rejudges", TableKind::Owned(TableOwner::Core)),
    (
        "codenexus_v2_schema_migrations",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_school_admins",
        TableKind::Owned(TableOwner::Core),
    ),
    ("codenexus_v2_sessions", TableKind::Owned(TableOwner::Core)),
    (
        "codenexus_v2_site_operators",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_site_settings",
        TableKind::Owned(TableOwner::Core),
    ),
    (
        "codenexus_v2_submissions",
        TableKind::Owned(TableOwner::Core),
    ),
    ("codenexus_v2_tasks", TableKind::Owned(TableOwner::Core)),
    (
        "codenexus_v2_virtual_sessions",
        TableKind::Owned(TableOwner::Core),
    ),
    // ── Samples (1 table) ──────────────────────────────────────────────────
    (
        "codenexus_v2_sample_results",
        TableKind::Owned(TableOwner::Samples),
    ),
    // ── Community (9 tables) ───────────────────────────────────────────────
    (
        "codenexus_v2_announcements",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_content_reports",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_direct_messages",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_notifications",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_problem_discussions",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_study_group_lists",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_study_group_members",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_study_groups",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_user_follows",
        TableKind::Owned(TableOwner::Community),
    ),
    // ── Learning (5 tables) ────────────────────────────────────────────────
    (
        "codenexus_v2_personal_lists",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_saved_problems",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_track_stages",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_training_tracks",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_wrong_book",
        TableKind::Owned(TableOwner::Learning),
    ),
    // ── Teaching (8 tables) ────────────────────────────────────────────────
    (
        "codenexus_v2_assignment_extensions",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_assignment_revisions",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_assignments",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_class_tiers",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_code_annotations",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_grade_appeals",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_homework",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_school_rosters",
        TableKind::Owned(TableOwner::Teaching),
    ),
    // ── Events projection & Core local projections (11 tables) ─────────────
    (
        "codenexus_v2_learning_judgments",
        TableKind::Owned(TableOwner::Events),
    ),
    (
        "codenexus_v2_core_consumed_events",
        TableKind::Owned(TableOwner::Events),
    ),
    (
        "codenexus_v2_core_proj_announcements",
        TableKind::Owned(TableOwner::Events),
    ),
    (
        "codenexus_v2_core_proj_assignment_extensions",
        TableKind::Owned(TableOwner::Events),
    ),
    (
        "codenexus_v2_core_proj_assignment_revisions",
        TableKind::Owned(TableOwner::Events),
    ),
    (
        "codenexus_v2_core_proj_assignments",
        TableKind::Owned(TableOwner::Events),
    ),
    (
        "codenexus_v2_core_proj_class_tiers",
        TableKind::Owned(TableOwner::Events),
    ),
    (
        "codenexus_v2_core_proj_content_reports",
        TableKind::Owned(TableOwner::Events),
    ),
    (
        "codenexus_v2_core_proj_grade_appeals",
        TableKind::Owned(TableOwner::Events),
    ),
    (
        "codenexus_v2_core_proj_homework",
        TableKind::Owned(TableOwner::Events),
    ),
    (
        "codenexus_v2_core_proj_school_rosters",
        TableKind::Owned(TableOwner::Events),
    ),
    // ── Community domain outbox, migrations & local projections (15 tables) ─
    (
        "codenexus_v2_community_migrations",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_outbox",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_consumed_events",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_accounts",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_contest_rating_history",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_contests",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_legacy_receipts",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_problem_authors",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_problem_statements",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_public_catalog",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_ranking_names",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_school_admins",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_school_rosters",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_site_operators",
        TableKind::Owned(TableOwner::Community),
    ),
    (
        "codenexus_v2_community_proj_submissions",
        TableKind::Owned(TableOwner::Community),
    ),
    // ── Learning domain migrations & local projections (17 tables) ──────────
    (
        "codenexus_v2_learning_migrations",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_consumed_events",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_accounts",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_assignment_extensions",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_assignment_revisions",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_assignments",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_code_annotations",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_contest_rating_history",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_contest_ratings",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_legacy_receipts",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_problem_authors",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_problem_statements",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_public_catalog",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_ranking_names",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_school_rosters",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_site_operators",
        TableKind::Owned(TableOwner::Learning),
    ),
    (
        "codenexus_v2_learning_proj_submissions",
        TableKind::Owned(TableOwner::Learning),
    ),
    // ── Teaching domain outboxes, migrations & local projections (12 tables) ─
    (
        "codenexus_v2_teaching_migrations",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_teaching_outbox",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_teaching_notification_outbox",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_teaching_consumed_events",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_teaching_proj_accounts",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_teaching_proj_legacy_problem_grants",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_teaching_proj_problem_authors",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_teaching_proj_problem_statements",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_teaching_proj_problem_versions",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_teaching_proj_public_catalog",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_teaching_proj_school_admins",
        TableKind::Owned(TableOwner::Teaching),
    ),
    (
        "codenexus_v2_teaching_proj_submissions",
        TableKind::Owned(TableOwner::Teaching),
    ),
    // ── Cross-Domain Append-Only Outbox Queues (3 tables) ──────────────────
    (
        "codenexus_v2_outbox",
        TableKind::OutboxQueue {
            producers: &[TableOwner::Core, TableOwner::Events],
            consumers: &[TableOwner::Events],
        },
    ),
    (
        "codenexus_v2_domain_outbox",
        TableKind::OutboxQueue {
            producers: &[TableOwner::Core],
            consumers: &[TableOwner::Events],
        },
    ),
    (
        "codenexus_v2_notification_outbox",
        TableKind::OutboxQueue {
            producers: &[TableOwner::Core, TableOwner::Teaching],
            consumers: &[TableOwner::Community, TableOwner::Events],
        },
    ),
];

pub fn lookup_table(table: &str) -> Option<TableKind> {
    TABLE_OWNERSHIP
        .iter()
        .find_map(|(name, kind)| (*name == table).then_some(*kind))
}

pub fn can_write_table(owner: TableOwner, table: &str, is_insert_only: bool) -> bool {
    match lookup_table(table) {
        Some(TableKind::Owned(expected)) => expected == owner,
        Some(TableKind::OutboxQueue {
            producers,
            consumers,
        }) => {
            if consumers.contains(&owner) {
                true
            } else {
                is_insert_only && producers.contains(&owner)
            }
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ownership_table_is_unique_and_well_formed() {
        let mut seen = HashSet::new();
        for &(table, kind) in TABLE_OWNERSHIP {
            assert!(
                table.starts_with("codenexus_v2_"),
                "unexpected table prefix: {table}"
            );
            assert!(seen.insert(table), "duplicate ownership entry for {table}");
            if let TableKind::OutboxQueue {
                producers,
                consumers,
            } = kind
            {
                assert!(!producers.is_empty(), "{table} must declare producers");
                assert!(!consumers.is_empty(), "{table} must declare consumers");
            }
        }
        assert_eq!(TABLE_OWNERSHIP.len(), 129);
    }

    #[test]
    fn single_writer_rules_block_cross_domain_writes() {
        assert!(can_write_table(
            TableOwner::Community,
            "codenexus_v2_notifications",
            false
        ));
        assert!(!can_write_table(
            TableOwner::Core,
            "codenexus_v2_notifications",
            true
        ));
        assert!(!can_write_table(
            TableOwner::Teaching,
            "codenexus_v2_notifications",
            true
        ));
        assert!(can_write_table(
            TableOwner::Core,
            "codenexus_v2_notification_outbox",
            true
        ));
        assert!(!can_write_table(
            TableOwner::Core,
            "codenexus_v2_notification_outbox",
            false
        ));
        assert!(can_write_table(
            TableOwner::Teaching,
            "codenexus_v2_notification_outbox",
            true
        ));
        assert!(can_write_table(
            TableOwner::Community,
            "codenexus_v2_notification_outbox",
            false
        ));
        assert!(!can_write_table(
            TableOwner::Teaching,
            "codenexus_v2_submissions",
            true
        ));
        assert!(!can_write_table(
            TableOwner::Learning,
            "codenexus_v2_problem_drafts",
            true
        ));
    }
}
