use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

static LIBPYTHON_SO_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|/)libpython3\.(1[2-9])(t)?\.(?:so|dylib)(?:\.[0-9]+)*$").unwrap()
});

static STATIC_PYTHON_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|/)python3\.(1[2-9])(t)?$").unwrap());

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibPythonMatch {
    pub path: String,
    pub minor: u32,
    pub free_threaded: bool,
    pub is_shared: bool,
    pub is_static: bool,
}

impl LibPythonMatch {
    pub fn version_hex_estimate(&self) -> u32 {
        (3u32 << 24) | (self.minor << 16)
    }
}

/// Matches `libpython3\.(1[2-9])t?\.so` (and `.dylib`) shared libraries and
/// static `python3.*` interpreter binaries.
pub fn match_libpython_binary(path: &str) -> Option<LibPythonMatch> {
    if let Some(caps) = LIBPYTHON_SO_RE.captures(path) {
        let minor = caps.get(1)?.as_str().parse::<u32>().ok()?;
        let free_threaded = caps.get(2).is_some();
        return Some(LibPythonMatch {
            path: path.to_string(),
            minor,
            free_threaded,
            is_shared: true,
            is_static: false,
        });
    }
    if let Some(caps) = STATIC_PYTHON_RE.captures(path) {
        let minor = caps.get(1)?.as_str().parse::<u32>().ok()?;
        let free_threaded = caps.get(2).is_some();
        return Some(LibPythonMatch {
            path: path.to_string(),
            minor,
            free_threaded,
            is_shared: false,
            is_static: true,
        });
    }
    None
}
