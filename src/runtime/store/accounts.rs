use std::{fmt, sync::OnceLock};

use super::{Result, Store};
use crate::api_keys::API_KEY_PREFIX;
use crate::identity::{
    dummy_verify, hash_password, login, zeroize_bytes, AccountRecord, LoginError,
    PasswordChangeRequired, Principal, Role, MAX_PASSWORD_BYTES,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};

const SESSION_DOMAIN: &[u8] = b"codenexus-v2-session\0";
const API_KEY_DOMAIN: &[u8] = b"codenexus-v2-api-key\0";
const PEPPER_DOMAIN: &[u8] = b"codenexus-v2-session-pepper\0";

static SESSION_PEPPER: OnceLock<Option<[u8; 32]>> = OnceLock::new();

#[derive(Debug, PartialEq, Eq)]
pub enum Registration {
    Created,
    IdUnavailable,
    Invalid,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PasswordChangeError {
    InvalidPassword,
    WrongCurrentPassword,
    NotFound,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ManagedAccount {
    pub id: String,
    pub role: String,
    pub enabled: bool,
    pub active_sessions: i64,
    pub is_site_operator: bool,
    pub admin_schools: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SitePolicy {
    pub allow_self_registration: bool,
    pub guest_public_access: bool,
}

impl Default for SitePolicy {
    fn default() -> Self {
        Self {
            allow_self_registration: true,
            guest_public_access: false,
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ViewerPrivileges {
    pub is_site_operator: bool,
    pub admin_schools: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct BatchAccountInput {
    pub id: String,
    pub password: Option<String>,
    pub role: Option<Role>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct CreatedAccountCredential {
    pub id: String,
    pub role: String,
    pub initial_password: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct BatchAccountError {
    pub id: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct BatchImportReport {
    pub created: Vec<CreatedAccountCredential>,
    pub skipped_existing: Vec<String>,
    pub invalid: Vec<BatchAccountError>,
}

pub const MAX_BATCH_IMPORT_ACCOUNTS: usize = 500;

fn generate_initial_password() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    let mut bytes = [0u8; 12];
    OsRng.fill_bytes(&mut bytes);
    bytes
        .iter()
        .map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char)
        .collect()
}

fn valid_account_id(id: &str) -> bool {
    !id.is_empty()
        && id.trim() == id
        && id.len() <= 256
        && !id.chars().any(char::is_control)
        && !id.chars().any(char::is_whitespace)
}

fn valid_school_id(id: &str) -> bool {
    !id.is_empty() && id.trim() == id && id.len() <= 128 && !id.chars().any(char::is_control)
}

/// A bearer credential returned once to the service for delivery to its caller.
pub struct Session {
    pub principal: Principal,
    pub token: String,
}

impl fmt::Debug for Session {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Session")
            .field("principal", &self.principal)
            .field("token", &"[REDACTED]")
            .finish()
    }
}

fn session_pepper() -> Option<&'static [u8; 32]> {
    SESSION_PEPPER
        .get_or_init(|| {
            let value = std::env::var("CODENEXUS_SESSION_PEPPER").ok()?;
            if value.is_empty() {
                return None;
            }
            Some(derive_pepper_key(value.as_bytes()))
        })
        .as_ref()
}

fn derive_pepper_key(pepper: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(PEPPER_DOMAIN);
    hasher.update(pepper);
    hasher.finalize().into()
}

/// RFC 2104 HMAC-SHA256 implemented over `sha2::Sha256` with stack zeroization.
pub(crate) fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_LEN: usize = 64;
    let mut key_block = [0u8; BLOCK_LEN];
    if key.len() > BLOCK_LEN {
        let hashed: [u8; 32] = Sha256::digest(key).into();
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK_LEN];
    let mut opad = [0x5cu8; BLOCK_LEN];
    for i in 0..BLOCK_LEN {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let mut inner_digest: [u8; 32] = inner.finalize().into();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let mac: [u8; 32] = outer.finalize().into();

    zeroize_bytes(&mut key_block);
    zeroize_bytes(&mut ipad);
    zeroize_bytes(&mut opad);
    zeroize_bytes(&mut inner_digest);
    mac
}

fn decode_token_bytes(token: &str) -> Option<[u8; 32]> {
    if token.len() != 43 {
        return None;
    }
    let mut raw = [0u8; 32];
    match URL_SAFE_NO_PAD.decode_slice(token, &mut raw) {
        Ok(32) => Some(raw),
        _ => {
            zeroize_bytes(&mut raw);
            None
        }
    }
}

fn digest_raw_with_pepper(raw: &[u8; 32], pepper: Option<&[u8; 32]>) -> [u8; 32] {
    match pepper {
        Some(key) => {
            let mut input = [0u8; SESSION_DOMAIN.len() + 32];
            input[..SESSION_DOMAIN.len()].copy_from_slice(SESSION_DOMAIN);
            input[SESSION_DOMAIN.len()..].copy_from_slice(raw);
            let mac = hmac_sha256(key, &input);
            zeroize_bytes(&mut input);
            mac
        }
        None => Sha256::digest(raw).into(),
    }
}

fn digest_pair(token: &str) -> Option<([u8; 32], Option<[u8; 32]>)> {
    let mut raw = decode_token_bytes(token)?;
    let pepper = session_pepper();
    let primary = digest_raw_with_pepper(&raw, pepper);
    let legacy = pepper.map(|_| Sha256::digest(raw).into());
    zeroize_bytes(&mut raw);
    Some((primary, legacy))
}

pub(super) fn digest_raw_api_key(raw: &[u8; 32]) -> [u8; 32] {
    match session_pepper() {
        Some(key) => {
            let mut input = [0u8; API_KEY_DOMAIN.len() + 32];
            input[..API_KEY_DOMAIN.len()].copy_from_slice(API_KEY_DOMAIN);
            input[API_KEY_DOMAIN.len()..].copy_from_slice(raw);
            let mac = hmac_sha256(key, &input);
            zeroize_bytes(&mut input);
            mac
        }
        None => {
            let mut hasher = Sha256::new();
            hasher.update(API_KEY_DOMAIN);
            hasher.update(raw);
            hasher.finalize().into()
        }
    }
}

pub(super) fn digest_api_key_pair(token: &str) -> Option<([u8; 32], Option<[u8; 32]>)> {
    let encoded = token.strip_prefix(API_KEY_PREFIX)?;
    let mut raw = decode_token_bytes(encoded)?;
    let primary = digest_raw_api_key(&raw);
    let legacy = session_pepper().map(|_| {
        let mut hasher = Sha256::new();
        hasher.update(API_KEY_DOMAIN);
        hasher.update(raw);
        hasher.finalize().into()
    });
    zeroize_bytes(&mut raw);
    Some((primary, legacy))
}

pub(super) fn session_pepper_enabled() -> bool {
    session_pepper().is_some()
}

pub(super) struct BatchSessionDigests {
    pub primary: Vec<Option<Vec<u8>>>,
    pub legacy: Option<Vec<Option<Vec<u8>>>>,
}

impl BatchSessionDigests {
    pub(super) fn with_capacity(capacity: usize) -> Self {
        Self {
            primary: Vec::with_capacity(capacity),
            legacy: session_pepper_enabled().then(|| Vec::with_capacity(capacity)),
        }
    }

    pub(super) fn push(&mut self, token: &str) {
        let pair = if token.starts_with(API_KEY_PREFIX) {
            digest_api_key_pair(token)
        } else {
            digest_pair(token)
        };
        self.primary.push(pair.map(|(primary, _)| primary.to_vec()));
        if let Some(legacy) = &mut self.legacy {
            legacy.push(pair.and_then(|(_, digest)| digest.map(|digest| digest.to_vec())));
        }
    }
}

fn revoke_reset_credentials(tx: &mut postgres::Transaction<'_>, id: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM public.codenexus_v2_sessions WHERE account_id=$1",
        &[&id],
    )?;
    tx.execute(
        "UPDATE public.codenexus_v2_api_keys SET revoked_at=statement_timestamp()
         WHERE account_id=$1 AND revoked_at IS NULL",
        &[&id],
    )?;
    Ok(())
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
            || password.len() > MAX_PASSWORD_BYTES
        {
            return Ok(Registration::Invalid);
        }
        let hash = hash_password(password)?;
        let inserted = self.client.execute(
            "INSERT INTO public.codenexus_v2_accounts (id, role, password_hash)
             SELECT $1,'student',$2
             WHERE NOT EXISTS (SELECT 1 FROM public.codenexus_v2_submissions WHERE learner_id=$1)
               AND NOT EXISTS (SELECT 1 FROM public.codenexus_v2_core_proj_assignments WHERE $1=ANY(students) OR $1=ANY(teachers))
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
        self.login_session(id, password, None)
    }

    /// A temporary password can only be exchanged for a session in the same
    /// transaction that replaces it. A normal login cannot change a password.
    pub fn login_session(
        &mut self,
        id: &str,
        password: &str,
        new_password: Option<&str>,
    ) -> Result<Session> {
        if id.trim().is_empty()
            || id.len() > 256
            || id.chars().any(char::is_control)
            || password.is_empty()
            || password.len() > MAX_PASSWORD_BYTES
        {
            return Err(LoginError.into());
        }
        let Some(row) = self.client.query_opt(
            "SELECT role, enabled, password_hash, must_change_password
             FROM public.codenexus_v2_accounts WHERE id=$1",
            &[&id],
        )?
        else {
            dummy_verify(password);
            return Err(LoginError.into());
        };
        let account = AccountRecord {
            id,
            role: row.get(0),
            enabled: row.get(1),
            password_hash: row.get(2),
        };
        let principal = login(&account, password)?;
        let new_hash = match (row.get::<_, bool>(3), new_password) {
            (true, Some(next))
                if next != password && (8..=MAX_PASSWORD_BYTES).contains(&next.len()) =>
            {
                Some(hash_password(next)?)
            }
            (true, _) => return Err(PasswordChangeRequired.into()),
            (false, Some(_)) => return Err(LoginError.into()),
            (false, None) => None,
        };
        let mut secret = [0u8; 32];
        OsRng.try_fill_bytes(&mut secret)?;
        let hash = digest_raw_with_pepper(&secret, session_pepper());
        let hash_slice: &[u8] = &hash;
        let token = URL_SAFE_NO_PAD.encode(secret);
        zeroize_bytes(&mut secret);
        let mut tx = self.client.transaction()?;
        // Serialize issuance with disable/reset. Hash verification runs outside the lock.
        if let Some(next) = new_hash {
            tx.query_opt(
                "UPDATE public.codenexus_v2_accounts
                 SET password_hash=$4, must_change_password=false
                 WHERE id=$1 AND enabled AND password_hash=$2 AND role=$3 AND must_change_password
                 RETURNING 1",
                &[&id, &account.password_hash, &account.role, &next],
            )?
            .ok_or(LoginError)?;
        } else {
            tx.query_opt(
                "SELECT 1 FROM public.codenexus_v2_accounts
                 WHERE id=$1 AND enabled AND password_hash=$2 AND role=$3 AND NOT must_change_password
                 FOR SHARE",
                &[&id, &account.password_hash, &account.role],
            )?.ok_or(LoginError)?;
        }
        tx.execute("INSERT INTO public.codenexus_v2_sessions (account_id, token_digest, expires_at) VALUES ($1,$2,statement_timestamp()+INTERVAL '12 hours')", &[&id,&hash_slice])?;
        tx.commit()?;
        Ok(Session { principal, token })
    }

    pub fn session_principal(&mut self, token: &str) -> Result<Option<Principal>> {
        session_principal_for_client(&mut self.client, token)
    }

    /// Recheck revocation on browser cache hits, including resets by another process.
    pub fn session_still_active(&mut self, token: &str, owner: &str) -> Result<bool> {
        session_still_active_for_client(&mut self.client, token, owner)
    }

    pub fn close_session(&mut self, token: &str) -> Result<()> {
        if let Some((primary, legacy)) = digest_pair(token) {
            let primary_slice: &[u8] = &primary;
            match legacy {
                Some(legacy_hash) => {
                    let legacy_slice: &[u8] = &legacy_hash;
                    self.client.execute(
                        "DELETE FROM public.codenexus_v2_sessions WHERE token_digest IN ($1, $2)",
                        &[&primary_slice, &legacy_slice],
                    )?;
                }
                None => {
                    self.client.execute(
                        "DELETE FROM public.codenexus_v2_sessions WHERE token_digest=$1",
                        &[&primary_slice],
                    )?;
                }
            }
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

    /// Self-service password change. Verifies the current password, updates the Argon2id hash,
    /// and revokes all other sessions for this account while preserving the active caller session.
    pub fn change_own_password(
        &mut self,
        principal: &Principal,
        current_token: &str,
        current_password: &str,
        new_password: &str,
    ) -> Result<std::result::Result<(), PasswordChangeError>> {
        if current_password.is_empty()
            || current_password.len() > MAX_PASSWORD_BYTES
            || new_password.len() < 8
            || new_password.len() > MAX_PASSWORD_BYTES
        {
            return Ok(Err(PasswordChangeError::InvalidPassword));
        }
        let Some(row) = self.client.query_opt(
            "SELECT role, enabled, password_hash FROM public.codenexus_v2_accounts WHERE id = $1",
            &[&principal.id()],
        )?
        else {
            return Ok(Err(PasswordChangeError::NotFound));
        };
        let account = AccountRecord {
            id: principal.id(),
            role: row.get(0),
            enabled: row.get(1),
            password_hash: row.get(2),
        };
        if login(&account, current_password).is_err() {
            return Ok(Err(PasswordChangeError::WrongCurrentPassword));
        }
        let new_hash = hash_password(new_password)?;
        let current_digest = digest_pair(current_token).map(|(p, _)| p.to_vec());
        let mut tx = self.client.transaction()?;
        if tx.execute(
            "UPDATE public.codenexus_v2_accounts SET password_hash = $2
             WHERE id = $1 AND enabled AND NOT must_change_password AND password_hash = $3",
            &[&principal.id(), &new_hash, &account.password_hash],
        )? == 0
        {
            return Ok(Err(PasswordChangeError::WrongCurrentPassword));
        }
        match current_digest {
            Some(digest) => {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_sessions WHERE account_id = $1 AND token_digest <> $2",
                    &[&principal.id(), &digest.as_slice()],
                )?;
            }
            None => {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_sessions WHERE account_id = $1",
                    &[&principal.id()],
                )?;
            }
        }
        tx.commit()?;
        Ok(Ok(()))
    }

    /// Read site-wide access & registration policy (safe fallback to default if table uninitialized).
    pub fn site_policy(&mut self) -> Result<SitePolicy> {
        let row = self.client.query_opt(
            "SELECT allow_self_registration, guest_public_access
             FROM public.codenexus_v2_site_settings
             WHERE id = 1",
            &[],
        )?;
        Ok(match row {
            Some(r) => SitePolicy {
                allow_self_registration: r.get(0),
                guest_public_access: r.get(1),
            },
            None => SitePolicy::default(),
        })
    }

    /// Trusted startup/CLI policy override.
    pub fn set_site_policy_trusted(
        &mut self,
        allow_self_registration: Option<bool>,
        guest_public_access: Option<bool>,
    ) -> Result<SitePolicy> {
        let cur = self.site_policy()?;
        let allow_reg = allow_self_registration.unwrap_or(cur.allow_self_registration);
        let guest_pub = guest_public_access.unwrap_or(cur.guest_public_access);
        let row = self.client.query_one(
            "INSERT INTO public.codenexus_v2_site_settings (id, allow_self_registration, guest_public_access, updated_at)
             VALUES (1, $1, $2, statement_timestamp())
             ON CONFLICT (id) DO UPDATE
             SET allow_self_registration = EXCLUDED.allow_self_registration,
                 guest_public_access = EXCLUDED.guest_public_access,
                 updated_at = statement_timestamp()
             RETURNING allow_self_registration, guest_public_access",
            &[&allow_reg, &guest_pub],
        )?;
        Ok(SitePolicy {
            allow_self_registration: row.get(0),
            guest_public_access: row.get(1),
        })
    }

    /// Site-operator live policy update.
    pub fn update_site_policy(
        &mut self,
        operator: &Principal,
        allow_self_registration: Option<bool>,
        guest_public_access: Option<bool>,
    ) -> Result<SitePolicy> {
        use super::operations::OperationError;
        if operator.role() != Role::Teacher {
            return Err(OperationError::Forbidden.into());
        }
        let mut tx = self.client.transaction()?;
        let ok = tx
            .query_opt(
                "SELECT 1
                 FROM public.codenexus_v2_site_operators o
                 JOIN public.codenexus_v2_accounts a ON a.id = o.teacher_id
                 WHERE o.teacher_id = $1 AND a.role = 'teacher' AND a.enabled",
                &[&operator.id()],
            )?
            .is_some();
        if !ok {
            return Err(OperationError::Forbidden.into());
        }
        let cur = tx.query_opt(
            "SELECT allow_self_registration, guest_public_access
             FROM public.codenexus_v2_site_settings WHERE id = 1 FOR UPDATE",
            &[],
        )?;
        let (cur_reg, cur_guest) = match cur {
            Some(r) => (r.get::<_, bool>(0), r.get::<_, bool>(1)),
            None => (
                SitePolicy::default().allow_self_registration,
                SitePolicy::default().guest_public_access,
            ),
        };
        let next_reg = allow_self_registration.unwrap_or(cur_reg);
        let next_guest = guest_public_access.unwrap_or(cur_guest);
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_site_settings (id, allow_self_registration, guest_public_access, updated_by, updated_at)
             VALUES (1, $1, $2, $3, statement_timestamp())
             ON CONFLICT (id) DO UPDATE
             SET allow_self_registration = EXCLUDED.allow_self_registration,
                 guest_public_access = EXCLUDED.guest_public_access,
                 updated_by = EXCLUDED.updated_by,
                 updated_at = statement_timestamp()
             RETURNING allow_self_registration, guest_public_access",
            &[&next_reg, &next_guest, &operator.id()],
        )?;
        tx.commit()?;
        Ok(SitePolicy {
            allow_self_registration: row.get(0),
            guest_public_access: row.get(1),
        })
    }

    /// Resolve effective site-operator and school-admin grants for bootstrap UI hints.
    pub fn viewer_privileges(&mut self, principal: &Principal) -> Result<ViewerPrivileges> {
        if principal.role() != Role::Teacher {
            return Ok(ViewerPrivileges::default());
        }
        let is_site_operator = self
            .client
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
                &[&principal.id()],
            )?
            .is_some();
        let rows = self.client.query(
            "SELECT school_id FROM public.codenexus_v2_school_admins
             WHERE teacher_id = $1 ORDER BY school_id COLLATE \"C\"",
            &[&principal.id()],
        )?;
        let admin_schools = rows.into_iter().map(|r| r.get::<_, String>(0)).collect();
        Ok(ViewerPrivileges {
            is_site_operator,
            admin_schools,
        })
    }

    /// Site-operator account directory (never returns password hashes).
    pub fn list_managed_accounts(
        &mut self,
        operator: &Principal,
        query: Option<&str>,
        limit: u16,
    ) -> Result<Vec<ManagedAccount>> {
        if operator.role() != Role::Teacher {
            return Err(super::operations::OperationError::Forbidden.into());
        }
        let limit = i64::from(limit.clamp(1, 100));
        let q = query
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 256 && !s.contains('\0'));
        let mut tx = self.client.transaction()?;
        let ok = tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
                &[&operator.id()],
            )?
            .is_some();
        if !ok {
            return Err(super::operations::OperationError::Forbidden.into());
        }
        let rows = tx.query(
            "SELECT a.id, a.role, a.enabled,
                    (SELECT count(*) FROM public.codenexus_v2_sessions s
                     WHERE s.account_id = a.id AND s.expires_at > statement_timestamp()),
                    EXISTS (SELECT 1 FROM public.codenexus_v2_site_operators o WHERE o.teacher_id = a.id),
                    COALESCE((SELECT array_agg(sa.school_id ORDER BY sa.school_id COLLATE \"C\")
                              FROM public.codenexus_v2_school_admins sa
                              WHERE sa.teacher_id = a.id), ARRAY[]::text[])
             FROM public.codenexus_v2_accounts a
             WHERE ($1::text IS NULL OR strpos(lower(a.id), lower($1)) > 0)
             ORDER BY a.role DESC, a.id COLLATE \"C\"
             LIMIT $2",
            &[&q, &limit],
        )?;
        tx.commit()?;
        Ok(rows
            .into_iter()
            .map(|r| ManagedAccount {
                id: r.get(0),
                role: r.get(1),
                enabled: r.get(2),
                active_sessions: r.get(3),
                is_site_operator: r.get(4),
                admin_schools: r.get(5),
            })
            .collect())
    }

    /// Site-operator direct account creation with optional operator/school-admin grant.
    pub fn create_managed_account(
        &mut self,
        operator: &Principal,
        target_id: &str,
        role: Role,
        password: &str,
        is_site_operator: bool,
        school_admin_id: Option<&str>,
    ) -> Result<ManagedAccount> {
        use super::operations::OperationError;
        if operator.role() != Role::Teacher {
            return Err(OperationError::Forbidden.into());
        }
        let target_id = target_id.trim();
        if !valid_account_id(target_id) {
            return Err(OperationError::InvalidInput("invalid_account_id").into());
        }
        if password.len() < 8 || password.len() > MAX_PASSWORD_BYTES {
            return Err(OperationError::InvalidInput("invalid_password").into());
        }
        let school_admin = school_admin_id.map(str::trim).filter(|s| !s.is_empty());
        if let Some(sid) = school_admin {
            if !valid_school_id(sid) {
                return Err(OperationError::InvalidInput("invalid_school_id").into());
            }
        }
        if (is_site_operator || school_admin.is_some()) && role != Role::Teacher {
            return Err(OperationError::InvalidInput("privileges_require_teacher").into());
        }
        let role_str = match role {
            Role::Teacher => "teacher",
            Role::Student => "student",
        };
        let hash = hash_password(password)?;
        let mut tx = self.client.transaction()?;
        let ok = tx
            .query_opt(
                "SELECT 1
                 FROM public.codenexus_v2_site_operators o
                 JOIN public.codenexus_v2_accounts a ON a.id = o.teacher_id
                 WHERE o.teacher_id = $1 AND a.role = 'teacher' AND a.enabled
                 FOR SHARE OF a",
                &[&operator.id()],
            )?
            .is_some();
        if !ok {
            return Err(OperationError::Forbidden.into());
        }
        let inserted = tx.execute(
            "INSERT INTO public.codenexus_v2_accounts (id, role, password_hash, must_change_password)
             VALUES ($1, $2, $3, true)
             ON CONFLICT (id) DO NOTHING",
            &[&target_id, &role_str, &hash],
        )?;
        if inserted == 0 {
            return Err(OperationError::InvalidInput("account_already_exists").into());
        }
        if is_site_operator {
            tx.execute(
                "INSERT INTO public.codenexus_v2_site_operators (teacher_id) VALUES ($1) ON CONFLICT DO NOTHING",
                &[&target_id],
            )?;
        }
        let mut admin_schools = Vec::new();
        if let Some(sid) = school_admin {
            tx.execute(
                "INSERT INTO public.codenexus_v2_school_admins (school_id, teacher_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                &[&sid, &target_id],
            )?;
            admin_schools.push(sid.to_owned());
        }
        tx.commit()?;
        Ok(ManagedAccount {
            id: target_id.to_owned(),
            role: role_str.to_owned(),
            enabled: true,
            active_sessions: 0,
            is_site_operator,
            admin_schools,
        })
    }

    /// Site-operator or school-admin batch account import with generated initial passwords.
    pub fn batch_import_accounts(
        &mut self,
        actor: &Principal,
        school_id: Option<&str>,
        items: &[BatchAccountInput],
    ) -> Result<BatchImportReport> {
        use super::operations::OperationError;
        if actor.role() != Role::Teacher {
            return Err(OperationError::Forbidden.into());
        }
        if items.is_empty() || items.len() > MAX_BATCH_IMPORT_ACCOUNTS {
            return Err(OperationError::InvalidInput("invalid_batch_size").into());
        }
        let school_scope = school_id.map(str::trim).filter(|s| !s.is_empty());
        if let Some(sid) = school_scope {
            if !valid_school_id(sid) {
                return Err(OperationError::InvalidInput("invalid_school_id").into());
            }
        }
        let mut tx = self.client.transaction()?;
        let is_operator = tx
            .query_opt(
                "SELECT 1
                 FROM public.codenexus_v2_site_operators o
                 JOIN public.codenexus_v2_accounts a ON a.id = o.teacher_id
                 WHERE o.teacher_id = $1 AND a.role = 'teacher' AND a.enabled
                 FOR SHARE OF a",
                &[&actor.id()],
            )?
            .is_some();
        let authorized = if is_operator {
            true
        } else if let Some(sid) = school_scope {
            tx.query_opt(
                "SELECT 1
                 FROM public.codenexus_v2_school_admins sa
                 JOIN public.codenexus_v2_accounts a ON a.id = sa.teacher_id
                 WHERE sa.school_id = $1 AND sa.teacher_id = $2 AND a.role = 'teacher' AND a.enabled",
                &[&sid, &actor.id()],
            )?
            .is_some()
        } else {
            false
        };
        if !authorized {
            return Err(OperationError::Forbidden.into());
        }

        let mut report = BatchImportReport::default();
        let mut seen = std::collections::HashSet::new();
        for item in items {
            let id = item.id.trim();
            if !valid_account_id(id) {
                report.invalid.push(BatchAccountError {
                    id: item.id.clone(),
                    reason: "invalid_account_id".to_owned(),
                });
                continue;
            }
            if !seen.insert(id.to_owned()) {
                report.skipped_existing.push(id.to_owned());
                continue;
            }
            let role = if is_operator && school_scope.is_none() {
                item.role.unwrap_or(Role::Student)
            } else {
                // School-scoped import is strictly limited to student accounts.
                Role::Student
            };
            let role_str = match role {
                Role::Teacher => "teacher",
                Role::Student => "student",
            };
            let password = match item
                .password
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(pw) => {
                    if pw.len() < 8 || pw.len() > MAX_PASSWORD_BYTES {
                        report.invalid.push(BatchAccountError {
                            id: id.to_owned(),
                            reason: "password_must_be_at_least_8_chars".to_owned(),
                        });
                        continue;
                    }
                    pw.to_owned()
                }
                None => generate_initial_password(),
            };
            let hash = hash_password(&password)?;
            let inserted = tx.execute(
                "INSERT INTO public.codenexus_v2_accounts (id, role, password_hash, must_change_password)
                 VALUES ($1, $2, $3, true)
                 ON CONFLICT (id) DO NOTHING",
                &[&id, &role_str, &hash],
            )?;
            if inserted == 1 {
                report.created.push(CreatedAccountCredential {
                    id: id.to_owned(),
                    role: role_str.to_owned(),
                    initial_password: password,
                });
            } else {
                report.skipped_existing.push(id.to_owned());
            }
        }
        tx.commit()?;
        Ok(report)
    }

    /// Site-operator account management: toggle enabled, switch role, reset password,
    /// or grant/revoke site-operator & school-admin scopes.
    #[allow(clippy::too_many_arguments)]
    pub fn update_managed_account(
        &mut self,
        operator: &Principal,
        target_id: &str,
        enabled: Option<bool>,
        role: Option<Role>,
        reset_password: Option<&str>,
        is_site_operator: Option<bool>,
        add_school_admin: Option<&str>,
        remove_school_admin: Option<&str>,
    ) -> Result<ManagedAccount> {
        use super::operations::OperationError;
        if operator.role() != Role::Teacher {
            return Err(OperationError::Forbidden.into());
        }
        let target_id = target_id.trim();
        if target_id.is_empty() || target_id.len() > 256 || target_id.contains('\0') {
            return Err(OperationError::InvalidInput("invalid_account_id").into());
        }
        if target_id == operator.id()
            && (enabled == Some(false)
                || role == Some(Role::Student)
                || is_site_operator == Some(false))
        {
            return Err(OperationError::InvalidInput("cannot_modify_self").into());
        }
        let add_school = add_school_admin.map(str::trim).filter(|s| !s.is_empty());
        let rem_school = remove_school_admin.map(str::trim).filter(|s| !s.is_empty());
        if let Some(sid) = add_school {
            if !valid_school_id(sid) {
                return Err(OperationError::InvalidInput("invalid_school_id").into());
            }
        }
        if let Some(sid) = rem_school {
            if !valid_school_id(sid) {
                return Err(OperationError::InvalidInput("invalid_school_id").into());
            }
        }
        let new_hash = match reset_password {
            Some(pw) => {
                if pw.len() < 8 || pw.len() > MAX_PASSWORD_BYTES {
                    return Err(OperationError::InvalidInput("invalid_password").into());
                }
                Some(hash_password(pw)?)
            }
            None => None,
        };
        let role_str = role.map(|r| match r {
            Role::Teacher => "teacher",
            Role::Student => "student",
        });
        let mut tx = self.client.transaction()?;
        let ok = tx
            .query_opt(
                "SELECT 1
                 FROM public.codenexus_v2_site_operators o
                 JOIN public.codenexus_v2_accounts a ON a.id = o.teacher_id
                 WHERE o.teacher_id = $1 AND a.role = 'teacher' AND a.enabled
                 FOR SHARE OF a",
                &[&operator.id()],
            )?
            .is_some();
        if !ok {
            return Err(OperationError::Forbidden.into());
        }
        // Prevent disabling, demoting, or revoking the last remaining enabled site operator.
        if enabled == Some(false) || role == Some(Role::Student) || is_site_operator == Some(false)
        {
            let is_target_operator = tx
                .query_opt(
                    "SELECT 1 FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
                    &[&target_id],
                )?
                .is_some();
            if is_target_operator {
                let other_ops: i64 = tx
                    .query_one(
                        "SELECT count(*)
                         FROM public.codenexus_v2_site_operators o
                         JOIN public.codenexus_v2_accounts a ON a.id = o.teacher_id
                         WHERE o.teacher_id <> $1 AND a.role = 'teacher' AND a.enabled",
                        &[&target_id],
                    )?
                    .get(0);
                if other_ops == 0 {
                    return Err(OperationError::InvalidInput("cannot_remove_last_operator").into());
                }
            }
        }
        let Some(row) = tx.query_opt(
            "UPDATE public.codenexus_v2_accounts
             SET enabled = COALESCE($2, enabled),
                 role = COALESCE($3, role),
                 password_hash = COALESCE($4, password_hash),
                 must_change_password = must_change_password OR $4 IS NOT NULL
             WHERE id = $1
             RETURNING id, role, enabled",
            &[&target_id, &enabled, &role_str, &new_hash],
        )?
        else {
            return Err(OperationError::NotFound.into());
        };
        let updated_role: String = row.get(1);
        let updated_enabled: bool = row.get(2);

        if updated_role != "teacher" {
            if is_site_operator == Some(true) || add_school.is_some() {
                return Err(OperationError::InvalidInput("privileges_require_teacher").into());
            }
            tx.execute(
                "DELETE FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
                &[&target_id],
            )?;
            tx.execute(
                "DELETE FROM public.codenexus_v2_school_admins WHERE teacher_id = $1",
                &[&target_id],
            )?;
        } else {
            if let Some(grant_op) = is_site_operator {
                if grant_op {
                    tx.execute(
                        "INSERT INTO public.codenexus_v2_site_operators (teacher_id) VALUES ($1) ON CONFLICT DO NOTHING",
                        &[&target_id],
                    )?;
                } else {
                    tx.execute(
                        "DELETE FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
                        &[&target_id],
                    )?;
                }
            }
            if let Some(sid) = add_school {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_school_admins (school_id, teacher_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                    &[&sid, &target_id],
                )?;
            }
            if let Some(sid) = rem_school {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_school_admins WHERE school_id = $1 AND teacher_id = $2",
                    &[&sid, &target_id],
                )?;
            }
        }

        if new_hash.is_some() {
            revoke_reset_credentials(&mut tx, target_id)?;
        } else if !updated_enabled {
            tx.execute(
                "DELETE FROM public.codenexus_v2_sessions WHERE account_id = $1",
                &[&target_id],
            )?;
        }
        let active_sessions: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_sessions WHERE account_id = $1 AND expires_at > statement_timestamp()",
                &[&target_id],
            )?
            .get(0);
        let eff_is_op = tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
                &[&target_id],
            )?
            .is_some();
        let eff_schools: Vec<String> = tx
            .query(
                "SELECT school_id FROM public.codenexus_v2_school_admins
                 WHERE teacher_id = $1 ORDER BY school_id COLLATE \"C\"",
                &[&target_id],
            )?
            .into_iter()
            .map(|r| r.get(0))
            .collect();
        tx.commit()?;
        Ok(ManagedAccount {
            id: row.get(0),
            role: updated_role,
            enabled: updated_enabled,
            active_sessions,
            is_site_operator: eff_is_op,
            admin_schools: eff_schools,
        })
    }

    /// Trusted account recovery. Existing sessions are revoked atomically.
    pub fn reset_account_password(&mut self, id: &str, password: &str) -> Result<()> {
        let hash = hash_password(password)?;
        let mut tx = self.client.transaction()?;
        if tx.execute(
            "UPDATE public.codenexus_v2_accounts SET password_hash=$2, must_change_password=true WHERE id=$1",
            &[&id, &hash],
        )? == 0
        {
            return Err("unknown account".into());
        }
        revoke_reset_credentials(&mut tx, id)?;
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

pub fn session_principal_for_client(
    client: &mut postgres::Client,
    token: &str,
) -> Result<Option<Principal>> {
    if token.starts_with(API_KEY_PREFIX) {
        return super::api_keys::authenticate_api_key_client(client, token);
    }
    let Some((primary, legacy)) = digest_pair(token) else {
        return Ok(None);
    };
    let primary_slice: &[u8] = &primary;
    let row = match legacy {
        Some(legacy_hash) => {
            let legacy_slice: &[u8] = &legacy_hash;
            client.query_opt(
                "SELECT id, role FROM public.codenexus_v2_sessions s JOIN public.codenexus_v2_accounts a ON a.id=s.account_id WHERE s.token_digest IN ($1, $2) AND a.enabled AND s.expires_at>statement_timestamp() LIMIT 1",
                &[&primary_slice, &legacy_slice],
            )?
        }
        None => client.query_opt(
            "SELECT id, role FROM public.codenexus_v2_sessions s JOIN public.codenexus_v2_accounts a ON a.id=s.account_id WHERE s.token_digest=$1 AND a.enabled AND s.expires_at>statement_timestamp()",
            &[&primary_slice],
        )?,
    };
    row.map(|row| {
        let role = match row.get::<_, &str>(1) {
            "student" => Role::Student,
            "teacher" | "admin" => Role::Teacher,
            _ => return Err(LoginError.into()),
        };
        Ok(Principal::from_active_session(row.get(0), role))
    })
    .transpose()
}

pub fn session_still_active_for_client(
    client: &mut postgres::Client,
    token: &str,
    owner: &str,
) -> Result<bool> {
    let Some((primary, legacy)) = digest_pair(token) else {
        return Ok(false);
    };
    let alternate = legacy.as_ref().map(|digest| digest.as_slice());
    Ok(client
        .query_opt(
            "SELECT 1 FROM public.codenexus_v2_sessions
         WHERE token_digest IN ($1, $2) AND account_id=$3 AND expires_at>statement_timestamp()
         LIMIT 1",
            &[&primary.as_slice(), &alternate, &owner],
        )?
        .is_some())
}

pub fn is_site_operator_for_client(
    client: &mut impl postgres::GenericClient,
    actor: &Principal,
) -> Result<bool> {
    if actor.role() != Role::Teacher {
        return Ok(false);
    }
    Ok(client
        .query_opt(
            "SELECT 1 FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
            &[&actor.id()],
        )?
        .is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_sha256_matches_rfc4231_test_vector_1() {
        let key = [0x0bu8; 20];
        let data = b"Hi There";
        let expected: [u8; 32] = [
            0xb0, 0x34, 0x4c, 0x61, 0xd8, 0xdb, 0x38, 0x53, 0x5c, 0xa8, 0xaf, 0xce, 0xaf, 0x0b,
            0xf1, 0x2b, 0x88, 0x1d, 0xc2, 0x00, 0xc9, 0x83, 0x3d, 0xa7, 0x26, 0xe9, 0x37, 0x6c,
            0x2e, 0x32, 0xcf, 0xf7,
        ];
        assert_eq!(hmac_sha256(&key, data), expected);
    }

    #[test]
    fn hmac_sha256_matches_rfc4231_long_key_vector_6() {
        let key = [0xaau8; 131];
        let data = b"Test Using Larger Than Block-Size Key - Hash Key First";
        let expected: [u8; 32] = [
            0x60, 0xe4, 0x31, 0x59, 0x1e, 0xe0, 0xb6, 0x7f, 0x0d, 0x8a, 0x26, 0xaa, 0xcb, 0xf5,
            0xb7, 0x7f, 0x8e, 0x0b, 0xc6, 0x21, 0x37, 0x28, 0xc5, 0x14, 0x05, 0x46, 0x04, 0x0f,
            0x0e, 0xe3, 0x7f, 0x54,
        ];
        assert_eq!(hmac_sha256(&key, data), expected);
    }

    #[test]
    fn token_digest_uses_keyed_domain_separated_hmac_when_peppered_and_raw_sha256_by_default() {
        let raw = [0x5au8; 32];
        let token = URL_SAFE_NO_PAD.encode(raw);
        let decoded = decode_token_bytes(&token).unwrap();
        assert_eq!(decoded, raw);
        assert_eq!(
            digest_raw_with_pepper(&decoded, None),
            <[u8; 32]>::from(Sha256::digest(raw))
        );
        let pepper_a = derive_pepper_key(b"pepper-alpha");
        let pepper_b = derive_pepper_key(b"pepper-beta");
        let keyed_a = digest_raw_with_pepper(&decoded, Some(&pepper_a));
        let keyed_b = digest_raw_with_pepper(&decoded, Some(&pepper_b));
        assert_ne!(keyed_a, <[u8; 32]>::from(Sha256::digest(raw)));
        assert_ne!(keyed_a, keyed_b);
        assert!(decode_token_bytes("too-short").is_none());
        assert!(decode_token_bytes(&format!("{}Z", &token[..42])).is_none());
    }

    #[test]
    fn session_debug_redacts_bearer_token() {
        let session = Session {
            principal: Principal::from_active_session("alice".into(), Role::Student),
            token: "secret-token-value".into(),
        };
        let rendered = format!("{session:?}");
        assert!(rendered.contains("[REDACTED]"));
        assert!(!rendered.contains("secret-token-value"));
    }
}
