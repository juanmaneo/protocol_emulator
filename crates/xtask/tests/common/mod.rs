// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Holds the scratch repository that the xtask tests build, so no test writes to the real tree.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process;

/// Holds a directory under the system temporary directory that stands in for the repository. The
/// directory is removed when the test ends, even when the test fails.
pub struct Scratch {
    root: PathBuf,
}

impl Scratch {
    /// Creates an empty directory named after `test`, so each test has its own directory.
    pub fn new(test: &str) -> io::Result<Self> {
        let root = env::temp_dir().join(format!("xtask-{}-{test}", process::id()));
        if root.exists() {
            fs::remove_dir_all(&root)?;
        }
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    /// Returns the directory that stands in for the repository root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Writes `text` to `relative` under the root, creating the parent directories.
    pub fn write(&self, relative: &str, text: &str) -> io::Result<()> {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, text)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best-effort: a failed removal must not hide the failure the test itself reports.
        let _ = fs::remove_dir_all(&self.root);
    }
}
