use std::{fmt, sync::OnceLock};

use super::{Result, Store};
use crate::api_keys::API_KEY_PREFIX;
use crate::identity::{
    dummy_verify, hash_password, login, zeroize_bytes, AccountRecord, LoginError, Principal, Role,
    MAX_PASSWORD_BYTES,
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
        if id.trim().is_empty()
            || id.len() > 256
            || id.chars().any(char::is_control)
            || password.is_empty()
            || password.len() > MAX_PASSWORD_BYTES
        {
            return Err(LoginError.into());
        }
        let Some(row) = self.client.query_opt(
            "SELECT role, enabled, password_hash FROM public.codenexus_v2_accounts WHERE id=$1",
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
        let mut secret = [0u8; 32];
        OsRng.try_fill_bytes(&mut secret)?;
        let hash = digest_raw_with_pepper(&secret, session_pepper());
        let hash_slice: &[u8] = &hash;
        let token = URL_SAFE_NO_PAD.encode(secret);
        zeroize_bytes(&mut secret);
        let mut tx = self.client.transaction()?;
        // Serialize issuance with disable/reset. Hash verification runs outside the lock.
        tx.query_opt("SELECT 1 FROM public.codenexus_v2_accounts WHERE id=$1 AND enabled AND password_hash=$2 AND role=$3 FOR SHARE", &[&id,&account.password_hash,&account.role])?.ok_or(LoginError)?;
        tx.execute("INSERT INTO public.codenexus_v2_sessions (account_id, token_digest, expires_at) VALUES ($1,$2,statement_timestamp()+INTERVAL '12 hours')", &[&id,&hash_slice])?;
        tx.commit()?;
        Ok(Session { principal, token })
    }

    pub fn session_principal(&mut self, token: &str) -> Result<Option<Principal>> {
        if token.starts_with(API_KEY_PREFIX) {
            return self.authenticate_api_key(token);
        }
        let Some((primary, legacy)) = digest_pair(token) else {
            return Ok(None);
        };
        let primary_slice: &[u8] = &primary;
        let row = match legacy {
            Some(legacy_hash) => {
                let legacy_slice: &[u8] = &legacy_hash;
                self.client.query_opt(
                    "SELECT id, role FROM public.codenexus_v2_sessions s JOIN public.codenexus_v2_accounts a ON a.id=s.account_id WHERE s.token_digest IN ($1, $2) AND a.enabled AND s.expires_at>statement_timestamp() LIMIT 1",
                    &[&primary_slice, &legacy_slice],
                )?
            }
            None => self.client.query_opt(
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
