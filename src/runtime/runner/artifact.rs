use super::{CompiledProgram, Result, RunResult};
use crate::ide::Language;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fs::File;
use std::sync::{Arc, Mutex};

// A native program has one sealed backing object, even across simultaneous
// cases and cache hits. Only the reference runner transports bytes on stdin.
#[derive(Clone)]
pub(super) enum Artifact {
    Reference(Vec<u8>),
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Shared(Arc<File>),
}

impl Artifact {
    pub(super) fn reference(&self) -> Result<&[u8]> {
        match self {
            Self::Reference(bytes) => Ok(bytes),
            Self::Shared(_) => Err("native artifact requires nsjail".into()),
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn seal(bytes: &[u8]) -> Result<Self> {
        use std::io::Write;
        use std::os::fd::{AsRawFd, FromRawFd};
        // SAFETY: the name is NUL terminated and we take ownership once.
        let fd = unsafe {
            libc::memfd_create(
                c"cn-program".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut file = unsafe { File::from_raw_fd(fd) };
        file.write_all(bytes)?;
        let seals =
            libc::F_SEAL_WRITE | libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL;
        // SAFETY: F_ADD_SEALS takes an integer mask on this owned descriptor.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, seals) } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(Self::Shared(Arc::new(file)))
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn seal(_: &[u8]) -> Result<Self> {
        Err("native artifacts require Linux".into())
    }
}

type Outcome = std::result::Result<CompiledProgram, (RunResult, Vec<u8>)>;
struct Entry {
    key: [u8; 32],
    program: CompiledProgram,
    size: u64,
}

// Each service runs against immutable toolchains. A deployment replaces both
// the service and its cache. Never retain failed compilations or diagnostics.
static CACHE: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());
const CACHE_BYTES: u64 = 128 << 20;

pub(super) fn cached_compile(
    language: Language,
    root: &str,
    source: &str,
    compile: impl FnOnce() -> Result<Outcome>,
) -> Result<Outcome> {
    let mut hash = Sha256::new();
    hash.update(language.as_str());
    hash.update([0]);
    hash.update(root);
    hash.update([0]);
    hash.update(source);
    let key = hash.finalize().into();
    {
        let mut cache = CACHE.lock().unwrap();
        if let Some(index) = cache.iter().position(|entry| entry.key == key) {
            let entry = cache.remove(index).unwrap();
            let hit = entry.program.clone();
            cache.push_back(entry);
            return Ok(Ok(hit));
        }
    }
    let outcome = compile()?;
    if let Ok(program) = &outcome {
        let artifact = match program {
            CompiledProgram::Cpp(p) => &p.0,
            CompiledProgram::Java(p) => &p.0,
            CompiledProgram::Go(p) => &p.0,
            CompiledProgram::Rust(p) => &p.0,
        };
        let Artifact::Shared(file) = artifact else {
            return Err("unsealed native program".into());
        };
        let size = file.metadata()?.len();
        let mut cache = CACHE.lock().unwrap();
        // Concurrent misses compile independently without holding the cache lock.
        if let Some(entry) = cache.iter().find(|entry| entry.key == key) {
            return Ok(Ok(entry.program.clone()));
        }
        let mut total = size + cache.iter().map(|entry| entry.size).sum::<u64>();
        while total > CACHE_BYTES || cache.len() >= 128 {
            let Some(old) = cache.pop_front() else {
                return Ok(outcome);
            };
            total -= old.size;
        }
        cache.push_back(Entry {
            key,
            program: program.clone(),
            size,
        });
    }
    Ok(outcome)
}
