use super::{Principal, Result, Store};
use serde::Serialize;

/// The exact source the owner submitted. This response never includes judge inputs or outputs.
#[derive(Serialize)]
pub struct SubmissionSource {
    pub problem_id: String,
    pub revision: String,
    pub language: String,
    pub source: String,
}

impl Store {
    pub fn own_submission_source(
        &mut self,
        principal: &Principal,
        submission_id: &str,
    ) -> Result<Option<SubmissionSource>> {
        let row = self.client.query_opt(
            "SELECT problem_id,revision,language,source FROM public.codenexus_v2_submissions
             WHERE id=$1 AND learner_id=$2",
            &[&submission_id, &principal.id()],
        )?;
        row.map(|r| {
            Ok(SubmissionSource {
                problem_id: r.get(0),
                revision: r.get(1),
                language: r.get(2),
                source: String::from_utf8(r.get(3))?,
            })
        })
        .transpose()
    }
}
