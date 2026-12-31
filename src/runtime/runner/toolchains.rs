use super::{native, Result};
#[cfg(feature = "docker-reference")]
use super::{validate_cpp_image, validate_docker_image};
use crate::ide::Language;
use std::env;

// The existing execution APIs accept a toolchain reference by string. This
// reference is deliberately invalid as a Docker image, including on legacy paths.
pub(super) const NSJAIL_FULL: &str = "<nsjail:full>";
pub(super) const NSJAIL_PYTHON: &str = "<nsjail:python3>";
pub(super) const NSJAIL_GCC: &str = "<nsjail:gcc>";

#[derive(Default)]
pub struct Toolchains {
    pub python: Option<String>,
    pub cpp: Option<String>,
    pub c11: Option<String>,
    pub java: Option<String>,
    pub rust: Option<String>,
    pub go: Option<String>,
    pub nodejs: Option<String>,
    pub pypy3: Option<String>,
}

#[cfg(feature = "docker-reference")]
fn image(key: &str, pinned: bool) -> Result<Option<String>> {
    let value = match env::var(key) {
        Ok(value) if value.trim().is_empty() => return Ok(None),
        Ok(value) => value,
        Err(env::VarError::NotPresent) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if pinned {
        validate_cpp_image(&value)?;
    } else {
        validate_docker_image(&value)?;
    }
    Ok(Some(value))
}

impl Toolchains {
    pub fn configured() -> Result<Self> {
        match env::var("CODENEXUS_JUDGE_BACKEND").as_deref() {
            Ok("nsjail") | Err(env::VarError::NotPresent) => {
                native::validate_config()?;
                let full = native::full_enabled().then(|| NSJAIL_FULL.to_owned());
                let gcc = native::gcc_enabled().then(|| NSJAIL_GCC.to_owned());
                Ok(Self {
                    cpp: gcc.clone(),
                    c11: gcc,
                    python: Some(NSJAIL_PYTHON.into()),
                    java: full.clone(),
                    rust: full.clone(),
                    go: full.clone(),
                    nodejs: full.clone(),
                    pypy3: full,
                })
            }
            #[cfg(feature = "docker-reference")]
            Ok("docker") => Self::docker_reference(),
            _ => Err("expected CODENEXUS_JUDGE_BACKEND=nsjail".into()),
        }
    }

    #[cfg(feature = "docker-reference")]
    fn docker_reference() -> Result<Self> {
        Ok(Self {
            python: image("CODENEXUS_PYTHON_IMAGE", false)?,
            cpp: image("CODENEXUS_CPP_IMAGE", true)?,
            c11: image("CODENEXUS_C_IMAGE", true)?,
            java: image("CODENEXUS_JAVA_IMAGE", false)?,
            rust: image("CODENEXUS_RUST_IMAGE", false)?,
            go: image("CODENEXUS_GO_IMAGE", false)?,
            nodejs: image("CODENEXUS_NODE_IMAGE", false)?,
            pypy3: image("CODENEXUS_PYPY_IMAGE", false)?,
        })
    }

    pub fn has_all_languages(&self) -> bool {
        self.python.is_some()
            && self.cpp.is_some()
            && self.java.is_some()
            && self.rust.is_some()
            && self.go.is_some()
            && self.nodejs.is_some()
            && self.pypy3.is_some()
    }

    pub fn is_native(&self) -> bool {
        self.python.as_deref() == Some(NSJAIL_PYTHON)
    }

    pub fn python(&self) -> Result<&str> {
        self.python
            .as_deref()
            .ok_or_else(|| "missing CODENEXUS_PYTHON_IMAGE".into())
    }

    pub fn image_for(&self, language: Language) -> Option<&str> {
        match language {
            Language::Python3 => self.python.as_deref(),
            Language::Cpp | Language::Cpp20 => self.cpp.as_deref(),
            Language::C11 => self.c11.as_deref().or(self.cpp.as_deref()),
            Language::Java => self.java.as_deref(),
            Language::Rust => self.rust.as_deref(),
            Language::Go => self.go.as_deref(),
            Language::NodeJs => self.nodejs.as_deref(),
            Language::PyPy3 => self.pypy3.as_deref(),
        }
    }
}
