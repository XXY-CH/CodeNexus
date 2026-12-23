use std::collections::BTreeSet;
use std::fmt;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand_core::{OsRng, RngCore};
use serde::Serialize;

use super::{
    accounts::{digest_api_key_pair, digest_raw_api_key},
    Result, Store,
};
use crate::api_keys::{normalize_scopes, ApiScope, API_KEY_PREFIX};
use crate::identity::{zeroize_bytes, Principal, Role};

pub const MAX_ACTIVE_KEYS_PER_ACCOUNT: i64 = 20;
pub const MAX_API_KEY_TTL_DAYS: i64 = 365;
pub const MAX_AUDIT_PATH_LEN: usize = 256;

#[derive(Debug, Clone, Serialize)]
pub struct ApiKeySummary {
    pub key_id: String,
    pub name: String,
    pub key_prefix: String,
    pub scopes: Vec<ApiScope>,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub last_used_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub active: bool,
}

#[derive(Serialize)]
pub struct CreatedApiKey {
    pub key: ApiKeySummary,
    pub token: String,
}

impl fmt::Debug for CreatedApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreatedApiKey")
            .field("key", &self.key)
            .field("token", &"[REDACTED]")
            .finish()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ApiKeyAuditEntry {
    pub audit_id: i64,
    pub key_id: String,
    pub key_name: String,
    pub method: String,
    pub path: String,
    pub scope: String,
    pub status_code: i16,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiKeyError {
    InvalidName,
    InvalidScopes(String),
    InvalidTtl,
    LimitReached,
    NotFound,
}

impl fmt::Display for ApiKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => f.write_str("API key name must be 1 to 80 non-control characters"),
            Self::InvalidScopes(msg) => f.write_str(msg),
            Self::InvalidTtl => f.write_str("expires_in_days must be between 1 and 365"),
            Self::LimitReached => f.write_str("maximum active API keys reached (20)"),
            Self::NotFound => f.write_str("API key not found"),
        }
    }
}

impl std::error::Error for ApiKeyError {}

fn parse_scopes(raw: &[String]) -> BTreeSet<ApiScope> {
    raw.iter()
        .filter_map(|item| ApiScope::from_key(item))
        .collect()
}

fn generate_key_id() -> Result<String> {
    let mut bytes = [0u8; 9];
    OsRng.try_fill_bytes(&mut bytes)?;
    Ok(format!("ak_{}", URL_SAFE_NO_PAD.encode(bytes)))
}

impl Store {
    pub fn create_api_key(
        &mut self,
        owner: &Principal,
        name: &str,
        requested_scopes: &[ApiScope],
        expires_in_days: Option<i64>,
    ) -> Result<CreatedApiKey> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err(ApiKeyError::InvalidName.into());
        }
        let scopes =
            normalize_scopes(owner.role(), requested_scopes).map_err(ApiKeyError::InvalidScopes)?;
        if let Some(days) = expires_in_days {
            if !(1..=MAX_API_KEY_TTL_DAYS).contains(&days) {
                return Err(ApiKeyError::InvalidTtl.into());
            }
        }

        let mut secret = [0u8; 32];
        OsRng.try_fill_bytes(&mut secret)?;
        let digest = digest_raw_api_key(&secret);
        let digest_slice: &[u8] = &digest;
        let encoded = URL_SAFE_NO_PAD.encode(secret);
        zeroize_bytes(&mut secret);
        let token = format!("{API_KEY_PREFIX}{encoded}");
        let key_prefix = format!("{}{}…", API_KEY_PREFIX, &encoded[..8]);
        let key_id = generate_key_id()?;
        let scope_strs: Vec<String> = scopes.iter().map(|s| s.as_str().to_owned()).collect();

        let mut tx = self.client.transaction()?;
        // Lock owner row to enforce active key cap atomically.
        tx.query_opt(
            "SELECT 1 FROM public.codenexus_v2_accounts WHERE id = $1 AND enabled FOR SHARE",
            &[&owner.id()],
        )?
        .ok_or(ApiKeyError::NotFound)?;
        let active_count: i64 = tx
            .query_one(
                "SELECT COUNT(*) FROM public.codenexus_v2_api_keys
                 WHERE account_id = $1
                   AND revoked_at IS NULL
                   AND (expires_at IS NULL OR expires_at > statement_timestamp())",
                &[&owner.id()],
            )?
            .get(0);
        if active_count >= MAX_ACTIVE_KEYS_PER_ACCOUNT {
            return Err(ApiKeyError::LimitReached.into());
        }
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_api_keys
                (key_id, account_id, name, key_prefix, token_digest, scopes, expires_at)
             VALUES (
                $1, $2, $3, $4, $5, $6,
                CASE WHEN $7::bigint IS NULL THEN NULL
                     ELSE statement_timestamp() + ($7::bigint * INTERVAL '1 day') END
             )
             RETURNING
                EXTRACT(EPOCH FROM created_at)::bigint,
                EXTRACT(EPOCH FROM expires_at)::bigint",
            &[
                &key_id,
                &owner.id(),
                &name,
                &key_prefix,
                &digest_slice,
                &scope_strs,
                &expires_in_days,
            ],
        )?;
        tx.commit()?;

        let created_at: i64 = row.get(0);
        let expires_at: Option<i64> = row.get(1);
        Ok(CreatedApiKey {
            key: ApiKeySummary {
                key_id,
                name: name.to_owned(),
                key_prefix,
                scopes: scopes.into_iter().collect(),
                created_at,
                expires_at,
                last_used_at: None,
                revoked_at: None,
                active: true,
            },
            token,
        })
    }

    pub fn list_api_keys(&mut self, owner: &Principal) -> Result<Vec<ApiKeySummary>> {
        let rows = self.client.query(
            "SELECT
                key_id,
                name,
                key_prefix,
                scopes,
                EXTRACT(EPOCH FROM created_at)::bigint AS created_at,
                EXTRACT(EPOCH FROM expires_at)::bigint AS expires_at,
                EXTRACT(EPOCH FROM last_used_at)::bigint AS last_used_at,
                EXTRACT(EPOCH FROM revoked_at)::bigint AS revoked_at,
                (revoked_at IS NULL AND (expires_at IS NULL OR expires_at > statement_timestamp())) AS active
             FROM public.codenexus_v2_api_keys
             WHERE account_id = $1
             ORDER BY created_at DESC, key_id DESC",
            &[&owner.id()],
        )?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let raw_scopes: Vec<String> = row.get(3);
                ApiKeySummary {
                    key_id: row.get(0),
                    name: row.get(1),
                    key_prefix: row.get(2),
                    scopes: parse_scopes(&raw_scopes).into_iter().collect(),
                    created_at: row.get(4),
                    expires_at: row.get(5),
                    last_used_at: row.get(6),
                    revoked_at: row.get(7),
                    active: row.get(8),
                }
            })
            .collect())
    }

    pub fn revoke_api_key(&mut self, owner: &Principal, key_id: &str) -> Result<bool> {
        if key_id.trim().is_empty() || key_id.len() > 64 || key_id.contains('\0') {
            return Ok(false);
        }
        let updated = self.client.execute(
            "UPDATE public.codenexus_v2_api_keys
             SET revoked_at = COALESCE(revoked_at, statement_timestamp())
             WHERE key_id = $1 AND account_id = $2",
            &[&key_id, &owner.id()],
        )?;
        Ok(updated == 1)
    }

    pub fn authenticate_api_key(&mut self, token: &str) -> Result<Option<Principal>> {
        let Some((primary, legacy)) = digest_api_key_pair(token) else {
            return Ok(None);
        };
        let primary_slice: &[u8] = &primary;
        let row = match legacy {
            Some(legacy_hash) => {
                let legacy_slice: &[u8] = &legacy_hash;
                self.client.query_opt(
                    "SELECT k.key_id, a.id, a.role, k.scopes
                     FROM public.codenexus_v2_api_keys k
                     JOIN public.codenexus_v2_accounts a ON a.id = k.account_id
                     WHERE k.token_digest IN ($1, $2)
                       AND a.enabled
                       AND k.revoked_at IS NULL
                       AND (k.expires_at IS NULL OR k.expires_at > statement_timestamp())
                     LIMIT 1",
                    &[&primary_slice, &legacy_slice],
                )?
            }
            None => self.client.query_opt(
                "SELECT k.key_id, a.id, a.role, k.scopes
                 FROM public.codenexus_v2_api_keys k
                 JOIN public.codenexus_v2_accounts a ON a.id = k.account_id
                 WHERE k.token_digest = $1
                   AND a.enabled
                   AND k.revoked_at IS NULL
                   AND (k.expires_at IS NULL OR k.expires_at > statement_timestamp())",
                &[&primary_slice],
            )?,
        };
        let Some(row) = row else {
            return Ok(None);
        };
        let key_id: String = row.get(0);
        let account_id: String = row.get(1);
        let role = match row.get::<_, &str>(2) {
            "student" => Role::Student,
            "teacher" | "admin" => Role::Teacher,
            _ => return Ok(None),
        };
        let raw_scopes: Vec<String> = row.get(3);
        let scopes: BTreeSet<ApiScope> = parse_scopes(&raw_scopes)
            .into_iter()
            .filter(|s| s.allowed_for(role))
            .collect();
        Ok(Some(Principal::from_api_key(
            account_id, role, key_id, scopes,
        )))
    }

    pub fn record_api_key_audit(
        &mut self,
        key_id: &str,
        account_id: &str,
        method: &str,
        path: &str,
        scope: &str,
        status_code: u16,
    ) -> Result<()> {
        let safe_path: String = path
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_AUDIT_PATH_LEN)
            .collect();
        let code = i16::try_from(status_code).unwrap_or(500);
        let mut tx = self.client.transaction()?;
        tx.execute(
            "INSERT INTO public.codenexus_v2_api_key_audit
                (key_id, account_id, method, path, scope, status_code)
             VALUES ($1, $2, $3, $4, $5, $6)",
            &[&key_id, &account_id, &method, &safe_path, &scope, &code],
        )?;
        tx.execute(
            "UPDATE public.codenexus_v2_api_keys
             SET last_used_at = statement_timestamp()
             WHERE key_id = $1",
            &[&key_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_api_key_audit(
        &mut self,
        owner: &Principal,
        key_id_filter: Option<&str>,
        limit: i64,
    ) -> Result<Vec<ApiKeyAuditEntry>> {
        let limit = limit.clamp(1, 200);
        let rows = if let Some(key_id) = key_id_filter {
            self.client.query(
                "SELECT
                    au.audit_id, au.key_id, k.name, au.method, au.path, au.scope,
                    au.status_code, EXTRACT(EPOCH FROM au.created_at)::bigint
                 FROM public.codenexus_v2_api_key_audit au
                 JOIN public.codenexus_v2_api_keys k ON k.key_id = au.key_id
                 WHERE au.account_id = $1 AND au.key_id = $2
                 ORDER BY au.audit_id DESC
                 LIMIT $3",
                &[&owner.id(), &key_id, &limit],
            )?
        } else {
            self.client.query(
                "SELECT
                    au.audit_id, au.key_id, k.name, au.method, au.path, au.scope,
                    au.status_code, EXTRACT(EPOCH FROM au.created_at)::bigint
                 FROM public.codenexus_v2_api_key_audit au
                 JOIN public.codenexus_v2_api_keys k ON k.key_id = au.key_id
                 WHERE au.account_id = $1
                 ORDER BY au.audit_id DESC
                 LIMIT $2",
                &[&owner.id(), &limit],
            )?
        };
        Ok(rows
            .into_iter()
            .map(|row| ApiKeyAuditEntry {
                audit_id: row.get(0),
                key_id: row.get(1),
                key_name: row.get(2),
                method: row.get(3),
                path: row.get(4),
                scope: row.get(5),
                status_code: row.get(6),
                created_at: row.get(7),
            })
            .collect())
    }
}
