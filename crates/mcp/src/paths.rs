use std::path::{Path, PathBuf};

use vsplit_core::{Error, Result};

/// Environment variable with the directories MCP clients may read from and write to,
/// separated like `PATH`.
pub const ALLOWED_DIRS_ENV: &str = "VSPLIT_ALLOWED_DIRS";

/// Directories whose files MCP clients may use; with none, every path is refused.
#[derive(Debug, Clone, Default)]
pub struct AllowedDirs(Vec<PathBuf>);

impl AllowedDirs {
    /// Keeps the directories that exist, resolved to their real paths.
    pub fn new(dirs: impl IntoIterator<Item = PathBuf>) -> Self {
        Self(
            dirs.into_iter()
                .filter_map(|d| d.canonicalize().ok())
                .collect(),
        )
    }

    /// Reads [`ALLOWED_DIRS_ENV`].
    pub fn from_env() -> Self {
        Self::new(
            std::env::var_os(ALLOWED_DIRS_ENV)
                .iter()
                .flat_map(std::env::split_paths),
        )
    }

    pub fn dirs(&self) -> &[PathBuf] {
        &self.0
    }

    /// Real path of `path` if it exists inside an allowed directory. Resolving `..` and
    /// links first keeps traversal out; missing and foreign paths get the same error, so
    /// clients cannot probe for files outside.
    pub fn check(&self, path: &Path) -> Result<PathBuf> {
        path.canonicalize()
            .ok()
            .filter(|real| self.0.iter().any(|dir| real.starts_with(dir)))
            .ok_or_else(|| Error::PathNotAllowed(path.to_owned()))
    }
}
