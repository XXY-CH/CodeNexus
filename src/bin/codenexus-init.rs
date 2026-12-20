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

    let cpp_enabled = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => None,
        [arg] if arg == "--enable-cpp" => Some(true),
        [arg] if arg == "--disable-cpp" => Some(false),
        _ => return Err("usage: codenexus-init [--enable-cpp | --disable-cpp]".into()),
    };
    let database_url = std::env::var("CODENEXUS_DATABASE_URL")
        .map_err(|_| "CODENEXUS_DATABASE_URL environment variable is required")?;
    let mut store = Store::connect(&database_url)
        .map_err(|err| redact_database_url(&err.to_string()))?;
    store.init()?;
    if let Some(enabled) = cpp_enabled {
        store.set_cpp_enabled(enabled)?;
    }
    Ok(())
}
