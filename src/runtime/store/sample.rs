use super::{ExecutionLimits, Principal, Result, Store, SubmissionContext};
use crate::ide::{
    run_public_sample, AuthorizedProblem, JobReceipt, Language, PublicSample, PublicSampleJob,
};

pub struct SampleRequest<'a> {
    pub problem_id: &'a str,
    pub revision: &'a str,
    pub sample_id: &'a str,
    pub language: Language,
    pub source: String,
    pub receipt: JobReceipt,
}

pub struct PreparedSample {
    pub job: PublicSampleJob,
    pub limits: ExecutionLimits,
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
        let Some(detail) = self.scoped_problem(principal, scope, request.problem_id)? else {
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
        Ok(CompletedSample {
            feedback: crate::runtime::runner::execute_public_sample(image, &self.job, self.limits)?,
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
        let row = self.client.query_opt("SELECT feedback FROM public.codenexus_v2_sample_results WHERE job_id=$1 AND owner_id=$2", &[&job_id, &principal.id()])?;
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
        let row = self.client.query_opt("SELECT d.message,d.truncated FROM public.codenexus_v2_compile_diagnostics d
            JOIN public.codenexus_v2_all_tasks t USING(submission_id,attempt)
            JOIN public.codenexus_v2_submissions s ON s.id=t.submission_id
            WHERE d.submission_id=$1 AND s.learner_id=$2 AND t.result='\"compilation_error\"'::jsonb", &[&submission_id,&principal.id()])?;
        row.map(|r| {
            Ok(crate::runtime::runner::TextPreview {
                text: String::from_utf8(r.get(0))?,
                truncated: r.get(1),
            })
        })
        .transpose()
    }
}
