use super::{Principal, Result, Store};
use crate::identity::Role;
use codenexus_analysis::plagiarism::{
    compute_plagiarism_report, PlagiarismScanReport, PlagiarismSnapshotSet,
    StudentPlagiarismSnapshot, MAX_SCAN_STUDENTS,
};

pub enum PlagiarismScope {
    Assignment {
        class_id: String,
        assignment_id: String,
    },
    Contest {
        contest_id: String,
    },
}

impl Store {
    /// Load per-student code snapshots for plagiarism scanning across all 5 languages.
    /// Separates fast DB reads from CPU-heavy AST/shingle comparison.
    pub fn load_plagiarism_snapshots(
        &mut self,
        teacher: &Principal,
        scope: &PlagiarismScope,
        problem_id: &str,
    ) -> Result<Option<PlagiarismSnapshotSet>> {
        if teacher.role() != Role::Teacher {
            return Ok(None);
        }
        let problem_id = problem_id.trim();
        if problem_id.is_empty() || problem_id.len() > 256 || problem_id.contains('\0') {
            return Ok(None);
        }

        let rows = match scope {
            PlagiarismScope::Assignment {
                class_id,
                assignment_id,
            } => {
                if class_id.contains('\0') || assignment_id.contains('\0') {
                    return Ok(None);
                }
                let authorized = self
                    .client
                    .query_opt(
                        "SELECT 1 FROM public.codenexus_v2_core_proj_assignments
                         WHERE class_id = $1 AND assignment_id = $2 AND $3 = ANY(teachers)",
                        &[class_id, assignment_id, &teacher.id()],
                    )?
                    .is_some();
                if !authorized {
                    return Ok(None);
                }
                self.client.query(
                    "SELECT chosen.*, count(*) OVER () FROM (
                     SELECT DISTINCT ON (s.learner_id)
                            s.learner_id, s.id, s.language, s.source
                     FROM public.codenexus_v2_submissions s
                     JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                     WHERE s.class_id = $1 AND s.assignment_id = $2 AND s.problem_id = $3
                       AND s.language IN ('python3', 'cpp', 'java', 'rust', 'go')
                     ORDER BY s.learner_id, (t.result = '\"accepted\"'::jsonb) DESC NULLS LAST, s.received_at DESC, s.id DESC
                     ) chosen ORDER BY learner_id LIMIT $4",
                    &[class_id, assignment_id, &problem_id, &MAX_SCAN_STUDENTS],
                )?
            }
            PlagiarismScope::Contest { contest_id } => {
                if contest_id.contains('\0') {
                    return Ok(None);
                }
                let authorized = self
                    .client
                    .query_opt(
                        "SELECT 1 FROM public.codenexus_v2_contests
                         WHERE contest_id = $1 AND organizer_id = $2",
                        &[contest_id, &teacher.id()],
                    )?
                    .is_some();
                if !authorized {
                    return Ok(None);
                }
                self.client.query(
                    "SELECT chosen.*, count(*) OVER () FROM (
                     SELECT DISTINCT ON (s.learner_id)
                            s.learner_id, s.id, s.language, s.source
                     FROM public.codenexus_v2_submissions s
                     JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                     WHERE s.contest_id = $1 AND s.contest_official AND s.problem_id = $2
                       AND s.language IN ('python3', 'cpp', 'java', 'rust', 'go')
                     ORDER BY s.learner_id, (t.result = '\"accepted\"'::jsonb) DESC NULLS LAST, s.received_at DESC, s.id DESC
                     ) chosen ORDER BY learner_id LIMIT $3",
                    &[contest_id, &problem_id, &MAX_SCAN_STUDENTS],
                )?
            }
        };

        let total_students = rows.first().map_or(0, |row| row.get::<_, i64>(4) as usize);
        let mut snapshots = Vec::with_capacity(rows.len());
        for r in rows {
            let lang_str: String = r.get(2);
            let raw_src: Vec<u8> = r.get(3);
            let Ok(source) = String::from_utf8(raw_src) else {
                continue;
            };
            snapshots.push(StudentPlagiarismSnapshot {
                learner_id: r.get(0),
                submission_id: r.get(1),
                lang_str,
                source,
            });
        }

        Ok(Some(PlagiarismSnapshotSet {
            problem_id: problem_id.to_owned(),
            total_students,
            truncated: snapshots.len() < total_students,
            snapshots,
        }))
    }

    /// Pairwise plagiarism scan across students in a teacher's assignment or contest.
    pub fn scan_student_plagiarism(
        &mut self,
        teacher: &Principal,
        scope: &PlagiarismScope,
        problem_id: &str,
        min_coverage: f64,
    ) -> Result<Option<PlagiarismScanReport>> {
        let Some(set) = self.load_plagiarism_snapshots(teacher, scope, problem_id)? else {
            return Ok(None);
        };
        Ok(Some(compute_plagiarism_report(set, min_coverage)))
    }
}
