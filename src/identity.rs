use std::{collections::BTreeSet, fmt, sync::atomic};

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Algorithm, Argon2, Params, Version,
};
use rand_core::{OsRng, RngCore};

use crate::api_keys::ApiScope;

pub(crate) const MAX_PASSWORD_BYTES: usize = 1024;
const MAX_HASH_BYTES: usize = 256;
const ARGON2_M_COST: u32 = 19_456;
const ARGON2_T_COST: u32 = 2;
const ARGON2_P_COST: u32 = 1;
const ARGON2_OUTPUT_LEN: usize = 32;
const MIN_SALT_BYTES: usize = 16;
const MIN_HASH_OUTPUT_BYTES: usize = 32;
// Valid Argon2id v0x13 PHC string with OWASP parameters (m=19456, t=2, p=1, 16-byte salt, 32-byte tag)
// used exclusively to equalize login latency on missing, disabled, or malformed accounts.
const DUMMY_PASSWORD_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$QkJCQkJCQkJCQkJCQkJCQg$JCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQ";

fn argon2_engine() -> Argon2<'static> {
    let params = Params::new(
        ARGON2_M_COST,
        ARGON2_T_COST,
        ARGON2_P_COST,
        Some(ARGON2_OUTPUT_LEN),
    )
    .expect("OWASP Argon2id parameters must be valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// Constant-time byte-slice equality resistant to early-exit timing side channels.
pub fn ct_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in left.iter().zip(right.iter()) {
        diff |= std::hint::black_box(a ^ b);
    }
    std::hint::black_box(diff) == 0
}

/// Overwrite sensitive bytes in memory using volatile writes and a compiler fence.
pub fn zeroize_bytes(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` is a valid, aligned mutable reference inside `bytes`.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    atomic::compiler_fence(atomic::Ordering::SeqCst);
}

/// Overwrite a sensitive String's backing storage before clearing it.
pub fn zeroize_string(secret: &mut String) {
    // SAFETY: all-zero bytes are valid UTF-8 and the String is cleared immediately afterward.
    unsafe { zeroize_bytes(secret.as_bytes_mut()) };
    secret.clear();
}

/// Run a dummy Argon2id verification to prevent timing-based user enumeration.
pub(crate) fn dummy_verify(password: &str) {
    if password.is_empty() || password.len() > MAX_PASSWORD_BYTES {
        return;
    }
    if let Ok(hash) = PasswordHash::new(DUMMY_PASSWORD_HASH) {
        let _ = argon2_engine().verify_password(password.as_bytes(), &hash);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Student,
    Teacher,
}

/// Account data loaded by the service from its trusted account store.
pub struct AccountRecord<'a> {
    pub id: &'a str,
    pub enabled: bool,
    pub role: &'a str,
    pub password_hash: &'a str,
}

impl fmt::Debug for AccountRecord<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountRecord")
            .field("id", &self.id)
            .field("enabled", &self.enabled)
            .field("role", &self.role)
            .field("password_hash", &"[REDACTED]")
            .finish()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Principal {
    id: String,
    role: Role,
    api_key_id: Option<String>,
    scopes: Option<BTreeSet<ApiScope>>,
}

impl Principal {
    pub(crate) fn from_active_session(id: String, role: Role) -> Self {
        Self {
            id,
            role,
            api_key_id: None,
            scopes: None,
        }
    }

    pub(crate) fn from_api_key(
        id: String,
        role: Role,
        key_id: String,
        scopes: BTreeSet<ApiScope>,
    ) -> Self {
        Self {
            id,
            role,
            api_key_id: Some(key_id),
            scopes: Some(scopes),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn role(&self) -> Role {
        self.role
    }

    pub fn api_key_id(&self) -> Option<&str> {
        self.api_key_id.as_deref()
    }

    pub fn is_api_key(&self) -> bool {
        self.api_key_id.is_some()
    }

    pub fn scopes(&self) -> Option<&BTreeSet<ApiScope>> {
        self.scopes.as_ref()
    }

    pub fn allows(&self, scope: ApiScope) -> bool {
        match &self.scopes {
            None => true,
            Some(allowed) => allowed.contains(&scope),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoginError;

impl fmt::Display for LoginError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid credentials")
    }
}

impl std::error::Error for LoginError {}

#[derive(Debug)]
pub struct PasswordChangeRequired;

impl fmt::Display for PasswordChangeRequired {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("password change required")
    }
}

impl std::error::Error for PasswordChangeRequired {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PasswordHashError;

impl fmt::Display for PasswordHashError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("could not hash password")
    }
}

impl std::error::Error for PasswordHashError {}

/// Verify the password and derive the principal from the persisted account.
pub fn login(account: &AccountRecord<'_>, password: &str) -> Result<Principal, LoginError> {
    if password.is_empty() || password.len() > MAX_PASSWORD_BYTES {
        return Err(LoginError);
    }

    let role = match account.role {
        "student" => Some(Role::Student),
        "teacher" | "admin" => Some(Role::Teacher),
        _ => None,
    };

    if !account.enabled
        || account.id.trim().is_empty()
        || role.is_none()
        || account.password_hash.len() > MAX_HASH_BYTES
    {
        dummy_verify(password);
        return Err(LoginError);
    }
    let role = role.unwrap();

    let Ok(hash) = PasswordHash::new(account.password_hash) else {
        dummy_verify(password);
        return Err(LoginError);
    };
    let valid_salt = hash
        .salt
        .and_then(|salt| {
            let mut decoded = [0u8; 64];
            salt.decode_b64(&mut decoded)
                .ok()
                .map(|bytes| bytes.len() >= MIN_SALT_BYTES)
        })
        .unwrap_or(false);
    let valid_output = hash
        .hash
        .is_some_and(|output| output.len() >= MIN_HASH_OUTPUT_BYTES);
    if hash.algorithm.as_str() != "argon2id"
        || hash.version != Some(19)
        || !valid_salt
        || !valid_output
        || !hash
            .params
            .get_decimal("m")
            .is_some_and(|cost| (ARGON2_M_COST..=65_536).contains(&cost))
        || !hash
            .params
            .get_decimal("t")
            .is_some_and(|cost| (ARGON2_T_COST..=4).contains(&cost))
        || !hash
            .params
            .get_decimal("p")
            .is_some_and(|lanes| (1..=4).contains(&lanes))
    {
        dummy_verify(password);
        return Err(LoginError);
    }

    argon2_engine()
        .verify_password(password.as_bytes(), &hash)
        .map_err(|_| LoginError)?;
    Ok(Principal {
        id: account.id.to_owned(),
        role,
        api_key_id: None,
        scopes: None,
    })
}

/// Hash a provisioned password with a fresh random salt using OWASP Argon2id v0x13 parameters.
pub fn hash_password(password: &str) -> Result<String, PasswordHashError> {
    if password.is_empty() || password.len() > MAX_PASSWORD_BYTES {
        return Err(PasswordHashError);
    }
    let mut salt_bytes = [0u8; MIN_SALT_BYTES];
    OsRng
        .try_fill_bytes(&mut salt_bytes)
        .map_err(|_| PasswordHashError)?;
    let salt = SaltString::encode_b64(&salt_bytes).map_err(|_| PasswordHashError)?;
    argon2_engine()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| PasswordHashError)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "example test password";

    fn account(password_hash: &str) -> AccountRecord<'_> {
        AccountRecord {
            id: "school-account",
            enabled: true,
            role: "student",
            password_hash,
        }
    }

    #[test]
    fn login_uses_persisted_role_and_requires_the_password() {
        let hash = hash_password(PASSWORD).unwrap();
        let mut record = account(&hash);
        let student = login(&record, PASSWORD).unwrap();
        assert_eq!(student.id(), record.id);
        assert_eq!(student.role(), Role::Student);
        record.role = "teacher";
        assert_eq!(login(&record, PASSWORD).unwrap().role(), Role::Teacher);
        record.role = "admin";
        assert_eq!(login(&record, PASSWORD).unwrap().role(), Role::Teacher);
        assert_eq!(login(&record, "different password"), Err(LoginError));
    }

    #[test]
    fn login_rejects_disabled_and_unsupported_accounts() {
        let hash = hash_password(PASSWORD).unwrap();
        let mut record = account(&hash);
        for role in ["uoj", "legacy", "Teacher", " teacher", ""] {
            record.role = role;
            assert_eq!(login(&record, PASSWORD), Err(LoginError));
        }
        record.role = "student";
        record.enabled = false;
        assert_eq!(login(&record, PASSWORD), Err(LoginError));
        record.enabled = true;
        record.id = " ";
        assert_eq!(login(&record, PASSWORD), Err(LoginError));
    }

    #[test]
    fn login_rejects_malformed_hashes_and_out_of_policy_parameters() {
        let hash = hash_password(PASSWORD).unwrap();
        for invalid in [
            "plaintext".to_owned(),
            hash.replace("argon2id", "argon2i"),
            hash.replace("v=19", "v=16"),
            hash.replace("m=19456", "m=65537"),
            hash.replace("t=2", "t=1"),
            "$argon2id$v=19$m=19456,t=2,p=1$c2hvcnQ$JCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQ"
                .to_owned(),
            "$argon2id$v=19$m=19456,t=2,p=1$QkJCQkJCQkJCQkJCQkJCQg$c2hvcnQ".to_owned(),
        ] {
            assert_eq!(login(&account(&invalid), PASSWORD), Err(LoginError));
        }
    }

    #[test]
    fn provisioning_uses_fresh_salts_and_bounds_password_length() {
        let first = hash_password(PASSWORD).unwrap();
        let second = hash_password(PASSWORD).unwrap();
        assert!(first.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
        let first = PasswordHash::new(&first).unwrap();
        let second = PasswordHash::new(&second).unwrap();
        assert_ne!(first.salt, second.salt);
        assert_eq!(hash_password(""), Err(PasswordHashError));
        assert_eq!(
            hash_password(&"x".repeat(MAX_PASSWORD_BYTES + 1)),
            Err(PasswordHashError)
        );
    }

    #[test]
    fn dummy_hash_is_valid_owasp_argon2id_and_never_accepts() {
        let parsed = PasswordHash::new(DUMMY_PASSWORD_HASH).unwrap();
        assert_eq!(parsed.algorithm.as_str(), "argon2id");
        assert_eq!(parsed.version, Some(19));
        assert_eq!(parsed.params.get_decimal("m"), Some(ARGON2_M_COST));
        assert_eq!(parsed.params.get_decimal("t"), Some(ARGON2_T_COST));
        assert_eq!(parsed.params.get_decimal("p"), Some(ARGON2_P_COST));
        assert!(argon2_engine()
            .verify_password(PASSWORD.as_bytes(), &parsed)
            .is_err());
    }

    #[test]
    fn ct_eq_zeroize_and_debug_redaction_work() {
        assert!(ct_eq(b"secret-digest-123", b"secret-digest-123"));
        assert!(!ct_eq(b"secret-digest-123", b"secret-digest-124"));
        assert!(!ct_eq(b"short", b"longer"));

        let mut buf = [0xAAu8; 32];
        zeroize_bytes(&mut buf);
        assert_eq!(buf, [0u8; 32]);

        let mut s = String::from("top-secret-password");
        zeroize_string(&mut s);
        assert!(s.is_empty());

        let record = account("$argon2id$secret-hash-material");
        let debug = format!("{record:?}");
        assert!(debug.contains("[REDACTED]"));
        assert!(!debug.contains("secret-hash-material"));
    }
}
