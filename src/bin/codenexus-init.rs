//! Initialize or upgrade the database without starting an HTTP server or worker.
use codenexus_core::runtime::{
    store::{redact_database_url, Store},
    Result,
};

fn main() -> Result<()> {
    // Initialize tracing subscriber with environment filter
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    use codenexus_core::ide::Language;
    let mut toggles: Vec<(Language, bool)> = Vec::new();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--enable-cpp" => toggles.push((Language::Cpp, true)),
            "--disable-cpp" => toggles.push((Language::Cpp, false)),
            "--enable-java" => toggles.push((Language::Java, true)),
            "--disable-java" => toggles.push((Language::Java, false)),
            "--enable-rust" => toggles.push((Language::Rust, true)),
            "--disable-rust" => toggles.push((Language::Rust, false)),
            "--enable-go" => toggles.push((Language::Go, true)),
            "--disable-go" => toggles.push((Language::Go, false)),
            _ => {
                return Err(
                    "usage: codenexus-init [--enable-cpp|--disable-cpp|--enable-java|--disable-java|--enable-rust|--disable-rust|--enable-go|--disable-go]..."
                        .into(),
                )
            }
        }
    }
    let database_url = std::env::var("CODENEXUS_DATABASE_URL")
        .map_err(|_| "CODENEXUS_DATABASE_URL environment variable is required")?;
    let mut store = Store::connect(&database_url)
        .map_err(|err| redact_database_url(&err.to_string()))?;
    store.init()?;
    for (lang, enabled) in toggles {
        store.set_language_enabled(lang, enabled)?;
    }
    Ok(())
}
