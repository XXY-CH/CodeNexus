use super::{Result, Store};

impl Store {
    /// Admit one model attempt against the account's shared UTC day. Failures and
    /// timeouts still consume a reservation. This ledger measures neither tokens nor cost.
    pub fn reserve_ai_request(&mut self, account_id: &str, daily_limit: u32) -> Result<bool> {
        if daily_limit == 0 {
            return Ok(false);
        }
        // ON CONFLICT evaluates the predicate under the account/day row lock.
        let affected = self.client.execute(
            "INSERT INTO public.codenexus_v2_ai_quota AS quota (account_id, day_utc, request_count)
             VALUES ($1, (statement_timestamp() AT TIME ZONE 'UTC')::date, 1)
             ON CONFLICT (account_id, day_utc) DO UPDATE
             SET request_count = quota.request_count + 1
             WHERE quota.request_count < $2",
            &[&account_id, &i64::from(daily_limit)],
        )?;
        Ok(affected == 1)
    }
}
