//! Initialize or upgrade the database without starting an HTTP server or worker.
use codenexus_core::runtime::{store::Store, Result};

fn main() -> Result<()> {
    Store::connect(&std::env::var("CODENEXUS_DATABASE_URL")?)?.init()
}
