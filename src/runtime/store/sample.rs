use super::{ExecutionLimits, Principal, Result, StmtKey, Store, SubmissionContext};
use crate::ide::{
    run_public_sample, AuthorizedProblem, JobReceipt, Language, PublicSample, PublicSampleJob,
};

const SAMPLE_RESULT_SQL: &str =
    "SELECT feedback FROM public.codenexus_v2_sample_results WHERE job_id=$1 AND owner_id=$2";

const COMPILATION_DIAGNOSTIC_SQL: &str = "SELECT d.message, d.truncated
 FROM public.codenexus_v2_submissions s
 JOIN LATERAL (
     SELECT attempt, result FROM public.codenexus_v2_tasks
     WHERE s.language='python3' AND submission_id=s.id
     UNION ALL
     SELECT attempt, result FROM public.codenexus_v2_cpp_tasks
     WHERE s.language<>'python3' AND submission_id=s.id
     LIMIT 1
 ) t ON true
 JOIN public.codenexus_v2_compile_diagnostics d
   ON d.submission_id=s.id AND d.attempt=t.attempt
 LEFT JOIN public.codenexus_v2_contests c ON c.contest_id=s.contest_id
 WHERE s.id=$1 AND s.learner_id=$2 AND t.result='\"compilation_error\"'::jsonb
   AND (NOT $3 OR s.contest_id IS NULL OR (extract(epoch from statement_timestamp()) >= c.ends_at
        AND ((c.freeze_at IS NULL AND c.format <> 'OI') OR c.unfrozen)))";

pub struct SampleRequest<'a> {
    pub problem_id: &'a str,
    pub revision: &'a str,
    pub sample_id: &'a str,
    pub language: Language,
    pub source: String,
    pub receipt: JobReceipt,
}

pub struct CustomSampleRequest<'a> {
    pub problem_id: &'a str,
    pub revision: &'a str,
    pub custom_input: String,
    pub custom_expected: Option<String>,
    pub language: Language,
    pub source: String,
    pub receipt: JobReceipt,
}

pub struct PreparedSample {
    pub job: PublicSampleJob,
    pub limits: ExecutionLimits,
    checker: Option<String>,
    interactor: Option<String>,
    io_filename: Option<String>,
    answer_only: bool,
    custom_no_expected: bool,
}

impl Store {
    /// Resolve the authorized statement and sample on the server. A stale revision
    /// or inaccessible statement returns None. Enabled languages come from the backend.
    pub fn prepare_scoped_sample(
        &mut self,
        principal: &Principal,
        scope: &SubmissionContext,
        enabled: &[Language],
        request: SampleRequest<'_>,
    ) -> Result<Option<PreparedSample>> {
        let Some((detail, checker, interactor)) =
            self.scoped_problem_with_judge(principal, scope, request.problem_id)?
        else {
            return Ok(None);
        };
        if detail.entry.revision != request.revision {
            return Ok(None);
        }
        #[derive(serde::Deserialize)]
        struct StoredSample {
            id: String,
            input: String,
            expected: String,
        }
        let samples = serde_json::from_value::<Vec<StoredSample>>(detail.samples)?
            .into_iter()
            .map(|sample| PublicSample::new(sample.id, sample.input, sample.expected))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let problem = AuthorizedProblem::new(
            detail.entry.problem_id,
            detail.entry.revision,
            scope.clone(),
            enabled.iter().copied(),
            samples,
        )?;
        let job = run_public_sample(
            principal,
            &problem,
            request.receipt,
            request.language,
            request.source,
            request.sample_id,
        )?;
        Ok(Some(PreparedSample {
            job,
            limits: detail.limits,
            checker,
            interactor,
            io_filename: detail.io_filename,
            answer_only: detail.answer_only,
            custom_no_expected: false,
        }))
    }

    /// Run a custom stdin self-test bounded by the authorized problem's execution limits.
    pub fn prepare_custom_sample(
        &mut self,
        principal: &Principal,
        scope: &SubmissionContext,
        enabled: &[Language],
        request: CustomSampleRequest<'_>,
    ) -> Result<Option<PreparedSample>> {
        let Some((detail, checker, interactor)) =
            self.scoped_problem_with_judge(principal, scope, request.problem_id)?
        else {
            return Ok(None);
        };
        if detail.entry.revision != request.revision {
            return Ok(None);
        }
        if request.custom_input.contains('\0')
            || request
                .custom_expected
                .as_deref()
                .is_some_and(|exp| exp.contains('\0'))
        {
            return Err(crate::ide::IdeError::InvalidSample.into());
        }
        let custom_no_expected = request.custom_expected.is_none();
        let sample = PublicSample::new(
            "__custom__".to_owned(),
            request.custom_input,
            request.custom_expected.unwrap_or_default(),
        )?;
        let problem = AuthorizedProblem::new(
            detail.entry.problem_id,
            detail.entry.revision,
            scope.clone(),
            enabled.iter().copied(),
            [sample],
        )?;
        let job = run_public_sample(
            principal,
            &problem,
            request.receipt,
            request.language,
            request.source,
            "__custom__",
        )?;
        Ok(Some(PreparedSample {
            job,
            limits: detail.limits,
            checker: if custom_no_expected { None } else { checker },
            interactor,
            io_filename: detail.io_filename,
            answer_only: detail.answer_only,
            custom_no_expected,
        }))
    }
}

/// The private owner binding comes from the authorized job and follows it through
/// execution. Only the feedback is serializable for the client.
pub struct CompletedSample {
    owner: String,
    feedback: crate::runtime::runner::SampleExecution,
}

impl CompletedSample {
    pub fn feedback(&self) -> &crate::runtime::runner::SampleExecution {
        &self.feedback
    }
}

impl PreparedSample {
    /// Call on the worker pool, after releasing the preparation DB connection.
    pub fn execute(self, image: &str) -> Result<CompletedSample> {
        let python_image = (self.job.language() == Language::Python3).then_some(image);
        self.execute_with_python(image, python_image)
    }

    pub fn supports_native_python(&self) -> bool {
        self.job.language() == Language::Python3 && self.supports_native_stdio()
    }

    pub fn supports_native_stdio(&self) -> bool {
        matches!(
            self.job.language(),
            Language::Python3 | Language::C11 | Language::Cpp | Language::Cpp20
        ) && !self.requires_python_judge()
            && self.io_filename.is_none()
            && !self.answer_only
    }

    pub fn requires_python_judge(&self) -> bool {
        self.checker.is_some() || self.interactor.is_some()
    }

    pub fn execute_with_python(
        self,
        image: &str,
        python_image: Option<&str>,
    ) -> Result<CompletedSample> {
        use crate::runtime::runner::{execute_judged_sample, SampleJudge};
        let judge = if self.answer_only {
            SampleJudge::AnswerOnly {
                checker: match (self.checker.as_deref(), python_image) {
                    (Some(source), Some(img)) => Some((img, source)),
                    (Some(_), None) => return Err("public sample judge is unavailable".into()),
                    (None, _) => None,
                },
            }
        } else if self.custom_no_expected && self.interactor.is_none() {
            SampleJudge::Custom
        } else {
            match (
                self.checker.as_deref(),
                self.interactor.as_deref(),
                python_image,
            ) {
                (None, None, _) => SampleJudge::Text,
                (Some(source), None, Some(python_image)) => SampleJudge::Checker {
                    python_image,
                    source,
                },
                (None, Some(source), Some(python_image)) => SampleJudge::Interactive {
                    python_image,
                    source,
                },
                _ => return Err("public sample judge is unavailable".into()),
            }
        };
        Ok(CompletedSample {
            feedback: execute_judged_sample(
                image,
                &self.job,
                self.limits,
                judge,
                self.io_filename.as_deref(),
            )?,
            owner: self.job.author_id().to_owned(),
        })
    }
}

impl Store {
    /// Save a worker result under the server-issued job ID. Retrying the same
    /// write is harmless, while reuse of an ID for different feedback is rejected.
    pub fn save_sample_result(&mut self, completed: &CompletedSample) -> Result<()> {
        let feedback = &completed.feedback;
        let saved = self.client.execute(
            "INSERT INTO public.codenexus_v2_sample_results AS saved (job_id, owner_id, feedback)
             VALUES ($1,$2,$3) ON CONFLICT(job_id) DO UPDATE SET job_id=saved.job_id
             WHERE saved.owner_id=excluded.owner_id AND saved.feedback=excluded.feedback",
            &[
                &feedback.job_id,
                &completed.owner,
                &serde_json::to_vec(feedback)?,
            ],
        )?;
        if saved == 0 {
            return Err("sample job ID already in use".into());
        }
        Ok(())
    }

    pub fn sample_result(
        &mut self,
        principal: &Principal,
        job_id: &str,
    ) -> Result<Option<crate::runtime::runner::SampleExecution>> {
        if job_id.is_empty() || job_id.contains('\0') {
            return Ok(None);
        }
        let stmt = self.prepare_cached(StmtKey::SampleResult, SAMPLE_RESULT_SQL)?;
        let row = self.client.query_opt(&stmt, &[&job_id, &principal.id()])?;
        row.map(|row| Ok(serde_json::from_slice(row.get::<_, &[u8]>(0))?))
            .transpose()
    }
}

impl Store {
    /// A compiler message belongs to the current terminal attempt and its owner.
    pub fn own_compilation_diagnostic(
        &mut self,
        principal: &Principal,
        submission_id: &str,
    ) -> Result<Option<crate::runtime::runner::TextPreview>> {
        self.compilation_diagnostic(principal, submission_id, false)
    }

    /// Apply the same contest release rule as owner-facing judge details.
    pub fn visible_own_compilation_diagnostic(
        &mut self,
        principal: &Principal,
        submission_id: &str,
    ) -> Result<Option<crate::runtime::runner::TextPreview>> {
        self.compilation_diagnostic(principal, submission_id, true)
    }

    fn compilation_diagnostic(
        &mut self,
        principal: &Principal,
        submission_id: &str,
        respect_contest_visibility: bool,
    ) -> Result<Option<crate::runtime::runner::TextPreview>> {
        if submission_id.is_empty() || submission_id.contains('\0') {
            return Ok(None);
        }
        let stmt =
            self.prepare_cached(StmtKey::CompilationDiagnostic, COMPILATION_DIAGNOSTIC_SQL)?;
        let row = self.client.query_opt(
            &stmt,
            &[&submission_id, &principal.id(), &respect_contest_visibility],
        )?;
        row.map(|r| {
            Ok(crate::runtime::runner::TextPreview {
                text: String::from_utf8(r.get(0))?,
                truncated: r.get(1),
            })
        })
        .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a dedicated empty PostgreSQL database"]
    fn compilation_diagnostic_obeys_contest_release() {
        let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
        let mut store = Store::connect(&url).unwrap();
        store.init().unwrap();
        let mut student = |id| {
            store.register_student(id, "contest-test").unwrap();
            store.open_session(id, "contest-test").unwrap().principal
        };
        let owner = student("contest-owner");
        let other = student("contest-other");
        store.client.batch_execute(
            r#"
            INSERT INTO public.codenexus_v2_problem_versions(problem_id,revision,cases)
                VALUES ('compile','v1','[]');
            INSERT INTO public.codenexus_v2_contests(contest_id,organizer_id,starts_at,ends_at,freeze_at)
                VALUES ('compile-contest','organizer',1,4102444800,2);
            INSERT INTO public.codenexus_v2_contest_problems(contest_id,problem_id,revision)
                VALUES ('compile-contest','compile','v1');
            INSERT INTO public.codenexus_v2_contest_registrations(contest_id,learner_id)
                VALUES ('compile-contest','contest-owner');
            INSERT INTO public.codenexus_v2_submissions(
                id,learner_id,problem_id,revision,received_at,source,contest_id,contest_official,contest_received_at_us
            ) VALUES ('compile-receipt','contest-owner','compile','v1',3,'print('::bytea,'compile-contest',true,3000000);
            INSERT INTO public.codenexus_v2_tasks(submission_id,attempt,result)
                VALUES ('compile-receipt',1,'"compilation_error"');
            INSERT INTO public.codenexus_v2_compile_diagnostics(submission_id,attempt,message,truncated)
                VALUES ('compile-receipt',1,'SyntaxError'::bytea,false);
            "#,
        ).unwrap();
        let receipt = "compile-receipt";
        assert!(store
            .own_submission_source(&owner, receipt)
            .unwrap()
            .is_some());
        assert!(store
            .own_compilation_diagnostic(&owner, receipt)
            .unwrap()
            .is_some());
        assert!(store
            .visible_own_compilation_diagnostic(&owner, receipt)
            .unwrap()
            .is_none());
        store.client.execute(
            "UPDATE public.codenexus_v2_contests SET ends_at=4 WHERE contest_id='compile-contest'",
            &[],
        ).unwrap();
        assert!(store
            .visible_own_compilation_diagnostic(&owner, receipt)
            .unwrap()
            .is_none());
        store.client.execute(
            "UPDATE public.codenexus_v2_contests SET unfrozen=true WHERE contest_id='compile-contest'",
            &[],
        ).unwrap();
        let diagnostic = store
            .visible_own_compilation_diagnostic(&owner, receipt)
            .unwrap()
            .unwrap();
        assert_eq!(diagnostic.text, "SyntaxError");
        assert!(!diagnostic.truncated);
        assert!(store
            .visible_own_compilation_diagnostic(&other, receipt)
            .unwrap()
            .is_none());
        assert!(store
            .own_submission_source(&other, receipt)
            .unwrap()
            .is_none());
    }
}
