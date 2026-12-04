use std::fmt;

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2, Params,
};
use rand_core::{OsRng, RngCore};

pub(crate) const MAX_PASSWORD_BYTES: usize = 1024;
const MAX_HASH_BYTES: usize = 256;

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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Principal {
    id: String,
    role: Role,
}

impl Principal {
    pub(crate) fn from_active_session(id: String, role: Role) -> Self {
        Self { id, role }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn role(&self) -> Role {
        self.role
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
    if !account.enabled
        || account.id.trim().is_empty()
        || password.is_empty()
        || password.len() > MAX_PASSWORD_BYTES
        || account.password_hash.len() > MAX_HASH_BYTES
    {
        return Err(LoginError);
    }

    let role = match account.role {
        "student" => Role::Student,
        "teacher" | "admin" => Role::Teacher,
        _ => return Err(LoginError),
    };

    let hash = PasswordHash::new(account.password_hash).map_err(|_| LoginError)?;
    if hash.algorithm.as_str() != "argon2id"
        || hash.version != Some(19)
        || !hash
            .params
            .get_decimal("m")
            .is_some_and(|cost| (Params::DEFAULT_M_COST..=65_536).contains(&cost))
        || !hash
            .params
            .get_decimal("t")
            .is_some_and(|cost| (Params::DEFAULT_T_COST..=4).contains(&cost))
        || !hash
            .params
            .get_decimal("p")
            .is_some_and(|lanes| (1..=4).contains(&lanes))
    {
        return Err(LoginError);
    }

    Argon2::default()
        .verify_password(password.as_bytes(), &hash)
        .map_err(|_| LoginError)?;
    Ok(Principal {
        id: account.id.to_owned(),
        role,
    })
}

/// Hash a provisioned password with a fresh random salt.
pub fn hash_password(password: &str) -> Result<String, PasswordHashError> {
    if password.is_empty() || password.len() > MAX_PASSWORD_BYTES {
        return Err(PasswordHashError);
    }
    let mut salt_bytes = [0; 16];
    OsRng
        .try_fill_bytes(&mut salt_bytes)
        .map_err(|_| PasswordHashError)?;
    let salt = SaltString::encode_b64(&salt_bytes).map_err(|_| PasswordHashError)?;
    Argon2::default()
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
        ] {
            assert_eq!(login(&account(&invalid), PASSWORD), Err(LoginError));
        }
    }

    #[test]
    fn provisioning_uses_fresh_salts_and_bounds_password_length() {
        let first = hash_password(PASSWORD).unwrap();
        let second = hash_password(PASSWORD).unwrap();
        let first = PasswordHash::new(&first).unwrap();
        let second = PasswordHash::new(&second).unwrap();
        assert_ne!(first.salt, second.salt);
        assert_eq!(hash_password(""), Err(PasswordHashError));
        assert_eq!(
            hash_password(&"x".repeat(MAX_PASSWORD_BYTES + 1)),
            Err(PasswordHashError)
        );
    }
}
