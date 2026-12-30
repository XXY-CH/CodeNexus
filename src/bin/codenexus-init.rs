//! Initialize or upgrade the database, toggle languages, provision admin/teacher
//! accounts, and configure site policy without starting an HTTP server or worker.
use codenexus_core::{
    ide::Language,
    identity::Role,
    runtime::{
        store::{redact_database_url, Store},
        Result,
    },
};

fn usage() -> &'static str {
    "usage: codenexus-init [--core-only] \
     [--enable-cpp|--disable-cpp|--enable-c11|--disable-c11|--enable-cpp20|--disable-cpp20|--enable-java|--disable-java|--enable-rust|--disable-rust|--enable-go|--disable-go|--enable-nodejs|--disable-nodejs|--enable-pypy3|--disable-pypy3] \
     [--create-account <id>:<student|teacher>:<password>] \
     [--grant-site-operator <teacher_id>] [--revoke-site-operator <teacher_id>] \
     [--set-school-admins <school_id>:<t1,t2,...>] \
     [--allow-registration|--disable-registration] \
     [--allow-guest-access|--restrict-guest-access]"
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let mut core_only = false;
    let mut toggles: Vec<(Language, bool)> = Vec::new();
    let mut accounts: Vec<(String, Role, String)> = Vec::new();
    let mut site_ops: Vec<(String, bool)> = Vec::new();
    let mut school_admins: Vec<(String, Vec<String>)> = Vec::new();
    let mut allow_reg: Option<bool> = None;
    let mut guest_access: Option<bool> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--core-only" => core_only = true,
            "--enable-cpp" => toggles.push((Language::Cpp, true)),
            "--disable-cpp" => toggles.push((Language::Cpp, false)),
            "--enable-c11" => toggles.push((Language::C11, true)),
            "--disable-c11" => toggles.push((Language::C11, false)),
            "--enable-cpp20" => toggles.push((Language::Cpp20, true)),
            "--disable-cpp20" => toggles.push((Language::Cpp20, false)),
            "--enable-java" => toggles.push((Language::Java, true)),
            "--disable-java" => toggles.push((Language::Java, false)),
            "--enable-rust" => toggles.push((Language::Rust, true)),
            "--disable-rust" => toggles.push((Language::Rust, false)),
            "--enable-go" => toggles.push((Language::Go, true)),
            "--disable-go" => toggles.push((Language::Go, false)),
            "--enable-nodejs" => toggles.push((Language::NodeJs, true)),
            "--disable-nodejs" => toggles.push((Language::NodeJs, false)),
            "--enable-pypy3" => toggles.push((Language::PyPy3, true)),
            "--disable-pypy3" => toggles.push((Language::PyPy3, false)),
            "--allow-registration" => allow_reg = Some(true),
            "--disable-registration" => allow_reg = Some(false),
            "--allow-guest-access" => guest_access = Some(true),
            "--restrict-guest-access" => guest_access = Some(false),
            "--create-account" => {
                let spec = args.next().ok_or_else(usage)?;
                let mut parts = spec.splitn(3, ':');
                let id = parts.next().unwrap_or("").trim().to_owned();
                let role_raw = parts.next().unwrap_or("").trim();
                let password = parts.next().unwrap_or("").to_owned();
                let role = match role_raw {
                    "student" => Role::Student,
                    "teacher" | "admin" => Role::Teacher,
                    _ => {
                        return Err(
                            format!("invalid role '{role_raw}'; expected student|teacher").into(),
                        )
                    }
                };
                if id.is_empty() || password.len() < 8 {
                    return Err("account requires non-empty id and password >= 8 chars".into());
                }
                accounts.push((id, role, password));
            }
            "--grant-site-operator" => {
                let tid = args.next().ok_or_else(usage)?;
                site_ops.push((tid, true));
            }
            "--revoke-site-operator" => {
                let tid = args.next().ok_or_else(usage)?;
                site_ops.push((tid, false));
            }
            "--set-school-admins" => {
                let spec = args.next().ok_or_else(usage)?;
                let (school_id, rest) = spec.split_once(':').ok_or_else(usage)?;
                let teachers: Vec<String> = rest
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                school_admins.push((school_id.trim().to_owned(), teachers));
            }
            _ => return Err(usage().into()),
        }
    }

    let database_url = std::env::var("CODENEXUS_DATABASE_URL")
        .map_err(|_| "CODENEXUS_DATABASE_URL environment variable is required")?;
    let mut store =
        Store::connect(&database_url).map_err(|err| redact_database_url(&err.to_string()))?;
    if core_only {
        store.init_core_only()?;
    } else {
        store.init()?;
    }
    for (lang, enabled) in toggles {
        store.set_language_enabled(lang, enabled)?;
    }
    for (id, role, password) in accounts {
        match store.create_account(&id, role, &password) {
            Ok(()) => tracing::info!(account_id = %id, "created account"),
            Err(err) if err.to_string().contains("duplicate key") => {
                tracing::info!(account_id = %id, "account already exists, skipping");
            }
            Err(err) => return Err(err),
        }
    }
    for (tid, enabled) in site_ops {
        store.set_site_operator(&tid, enabled)?;
        tracing::info!(teacher_id = %tid, enabled, "updated site operator grant");
    }
    for (school_id, teachers) in school_admins {
        store.set_school_admins(&school_id, &teachers)?;
        tracing::info!(school_id = %school_id, count = teachers.len(), "updated school admins");
    }
    if allow_reg.is_some() || guest_access.is_some() {
        let policy = store.set_site_policy_trusted(allow_reg, guest_access)?;
        tracing::info!(?policy, "updated site policy");
    }
    Ok(())
}
