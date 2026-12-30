//! Standalone Teaching & Classroom Workflow service (`codenexus-teaching`).

use codenexus_core::runtime::{service::init_service_origin, Result};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let origin = init_service_origin()?;
    codenexus_teaching::serve(origin).await
}
