use super::{Result, Store};
use crate::identity::{hash_password, login, AccountRecord, LoginError, Principal, Role};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};

#[derive(Debug, PartialEq, Eq)]
pub enum Registration {
    Created,
    IdUnavailable,
    Invalid,
}

/// A bearer credential returned once to the service for delivery to its caller.
pub struct Session {
    pub principal: Principal,
    pub token: String,
}

pub(super) fn digest(token: &str) -> Option<Vec<u8>> {
    if token.len() != 43 {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(token).ok()?;
    (bytes.len() == 32).then(|| Sha256::digest(bytes).to_vec())
}

impl Store {
    /// Public signup only creates independent students. Imported accounts, including
    /// disabled accounts, and historical learner identities cannot be claimed.
    pub fn register_student(&mut self, id: &str, password: &str) -> Result<Registration> {
        if id.trim().is_empty()
            || id.trim() != id
            || id.len() > 256
            || id.chars().any(char::is_control)
            || password.is_empty()
            || password.len() > crate::identity::MAX_PASSWORD_BYTES
        {
            return Ok(Registration::Invalid);
        }
        let hash = hash_password(password)?;
        let inserted = self.client.execute(
            "INSERT INTO public.codenexus_v2_accounts (id, role, password_hash)
             SELECT $1,'student',$2
             WHERE NOT EXISTS (SELECT 1 FROM public.codenexus_v2_submissions WHERE learner_id=$1)
               AND NOT EXISTS (SELECT 1 FROM public.codenexus_v2_assignments WHERE $1=ANY(students) OR $1=ANY(teachers))
               AND NOT EXISTS (SELECT 1 FROM public.codenexus_v2_contest_registrations WHERE learner_id=$1)
               AND NOT EXISTS (SELECT 1 FROM public.codenexus_v2_contests WHERE organizer_id=$1)
             ON CONFLICT (id) DO NOTHING", &[&id,&hash])?;
        Ok(if inserted == 1 {
            Registration::Created
        } else {
            Registration::IdUnavailable
        })
    }

    /// Trusted provisioning boundary. An existing account ID is never overwritten.
    pub fn create_account(&mut self, id: &str, role: Role, password: &str) -> Result<()> {
        if id.trim().is_empty() {
            return Err("empty account ID".into());
        }
        let role = match role {
            Role::Teacher => "teacher",
            Role::Student => "student",
        };
        let hash = hash_password(password)?;
        self.client.execute(
            "INSERT INTO public.codenexus_v2_accounts (id, role, password_hash) VALUES ($1,$2,$3)",
            &[&id, &role, &hash],
        )?;
        Ok(())
    }

    pub fn open_session(&mut self, id: &str, password: &str) -> Result<Session> {
        let row = self
            .client
            .query_opt(
                "SELECT role, enabled, password_hash FROM public.codenexus_v2_accounts WHERE id=$1",
                &[&id],
            )?
            .ok_or(LoginError)?;
        let account = AccountRecord {
            id,
            role: row.get(0),
            enabled: row.get(1),
            password_hash: row.get(2),
        };
        let principal = login(&account, password)?;
        let mut secret = [0u8; 32];
        OsRng.try_fill_bytes(&mut secret)?;
        let hash = Sha256::digest(secret).to_vec();
        let mut tx = self.client.transaction()?;
        // Serialize issuance with disable/reset. Hash verification runs outside the lock.
        tx.query_opt("SELECT 1 FROM public.codenexus_v2_accounts WHERE id=$1 AND enabled AND password_hash=$2 AND role=$3 FOR SHARE", &[&id,&account.password_hash,&account.role])?.ok_or(LoginError)?;
        tx.execute("INSERT INTO public.codenexus_v2_sessions (account_id, token_digest, expires_at) VALUES ($1,$2,statement_timestamp()+INTERVAL '12 hours')", &[&id,&hash])?;
        tx.commit()?;
        Ok(Session {
            principal,
            token: URL_SAFE_NO_PAD.encode(secret),
        })
    }

    pub fn session_principal(&mut self, token: &str) -> Result<Option<Principal>> {
        let Some(hash) = digest(token) else {
            return Ok(None);
        };
        let row = self.client.query_opt("SELECT id, role FROM public.codenexus_v2_sessions s JOIN public.codenexus_v2_accounts a ON a.id=s.account_id WHERE s.token_digest=$1 AND a.enabled AND s.expires_at>statement_timestamp()", &[&hash])?;
        row.map(|row| {
            let role = match row.get::<_, &str>(1) {
                "student" => Role::Student,
                "teacher" => Role::Teacher,
                _ => return Err(LoginError.into()),
            };
            Ok(Principal::from_active_session(row.get(0), role))
        })
        .transpose()
    }

    pub fn close_session(&mut self, token: &str) -> Result<()> {
        if let Some(hash) = digest(token) {
            self.client.execute(
                "DELETE FROM public.codenexus_v2_sessions WHERE token_digest=$1",
                &[&hash],
            )?;
        }
        Ok(())
    }

    /// Trusted account-management operation. Disabling revokes every session.
    pub fn set_account_enabled(&mut self, id: &str, enabled: bool) -> Result<()> {
        let mut tx = self.client.transaction()?;
        if tx.execute(
            "UPDATE public.codenexus_v2_accounts SET enabled=$2 WHERE id=$1",
            &[&id, &enabled],
        )? == 0
        {
            return Err("unknown account".into());
        }
        if !enabled {
            tx.execute(
                "DELETE FROM public.codenexus_v2_sessions WHERE account_id=$1",
                &[&id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Trusted account recovery. Existing sessions are revoked atomically.
    pub fn reset_account_password(&mut self, id: &str, password: &str) -> Result<()> {
        let hash = hash_password(password)?;
        let mut tx = self.client.transaction()?;
        if tx.execute(
            "UPDATE public.codenexus_v2_accounts SET password_hash=$2 WHERE id=$1",
            &[&id, &hash],
        )? == 0
        {
            return Err("unknown account".into());
        }
        tx.execute(
            "DELETE FROM public.codenexus_v2_sessions WHERE account_id=$1",
            &[&id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn purge_expired_sessions(&mut self) -> Result<u64> {
        Ok(self.client.execute(
            "DELETE FROM public.codenexus_v2_sessions WHERE expires_at<=statement_timestamp()",
            &[],
        )?)
    }
}
