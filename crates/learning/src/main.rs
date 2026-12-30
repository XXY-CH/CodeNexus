//! Standalone Learning & Growth service (`codenexus-learning`).

use std::env;

use codenexus_core::runtime::{
    service::init_service_origin,
    store::{connect_postgres, redact_database_url},
    Result,
};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    if env::args().nth(1).as_deref() == Some("--migrate") {
        let db_url = env::var("CODENEXUS_LEARNING_DATABASE_URL")
            .or_else(|_| env::var("CODENEXUS_DATABASE_URL"))?;
        tokio::task::spawn_blocking(move || -> Result<()> {
            let mut client =
                connect_postgres(&db_url).map_err(|err| redact_database_url(&err.to_string()))?;
            codenexus_learning::migrations::apply(&mut client)?;
            Ok(())
        })
        .await??;
        tracing::info!("applied learning database migrations");
        return Ok(());
    }
    let origin = init_service_origin()?;
    codenexus_learning::serve(origin).await
}
