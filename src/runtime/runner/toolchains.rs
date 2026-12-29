use super::{native, validate_cpp_image, validate_docker_image, Result};
use crate::ide::Language;
use std::env;

// The existing execution APIs accept a toolchain reference by string. This
// reference is deliberately invalid as a Docker image, including on legacy paths.
pub(super) const NSJAIL_PYTHON: &str = "<nsjail:python3>";
pub(super) const NSJAIL_GCC: &str = "<nsjail:gcc>";
pub(super) const NSJAIL_JAVA: &str = "<nsjail:java>";
pub(super) const NSJAIL_RUST: &str = "<nsjail:rust>";
pub(super) const NSJAIL_GO: &str = "<nsjail:go>";
pub(super) const NSJAIL_NODE: &str = "<nsjail:nodejs>";
pub(super) const NSJAIL_PYPY: &str = "<nsjail:pypy3>";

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
            Ok("nsjail") => {
                native::validate_config()?;
                let gcc = native::gcc_enabled().then(|| NSJAIL_GCC.to_owned());
                return Ok(Self {
                    cpp: gcc.clone(),
                    c11: gcc,
                    python: Some(NSJAIL_PYTHON.into()),
                    java: native::language_enabled(Language::Java).then(|| NSJAIL_JAVA.into()),
                    rust: native::language_enabled(Language::Rust).then(|| NSJAIL_RUST.into()),
                    go: native::language_enabled(Language::Go).then(|| NSJAIL_GO.into()),
                    nodejs: native::language_enabled(Language::NodeJs).then(|| NSJAIL_NODE.into()),
                    pypy3: native::language_enabled(Language::PyPy3).then(|| NSJAIL_PYPY.into()),
                });
            }
            Ok("docker") | Err(env::VarError::NotPresent) => {}
            _ => return Err("CODENEXUS_JUDGE_BACKEND must be docker or nsjail".into()),
        }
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

    pub(super) fn is_native_image(image: &str) -> bool {
        matches!(
            image,
            NSJAIL_PYTHON
                | NSJAIL_GCC
                | NSJAIL_JAVA
                | NSJAIL_RUST
                | NSJAIL_GO
                | NSJAIL_NODE
                | NSJAIL_PYPY
        )
    }
}
