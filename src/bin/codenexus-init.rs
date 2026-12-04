//! Initialize or upgrade the database without starting an HTTP server or worker.
use codenexus_core::runtime::{store::Store, Result};

fn main() -> Result<()> {
    let cpp_enabled = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => None,
        [arg] if arg == "--enable-cpp" => Some(true),
        [arg] if arg == "--disable-cpp" => Some(false),
        _ => return Err("usage: codenexus-init [--enable-cpp | --disable-cpp]".into()),
    };
    let mut store = Store::connect(&std::env::var("CODENEXUS_DATABASE_URL")?)?;
    store.init()?;
    if let Some(enabled) = cpp_enabled {
        store.set_cpp_enabled(enabled)?;
    }
    Ok(())
}
