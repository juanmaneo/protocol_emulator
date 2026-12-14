// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const TEMPLATE: &str = "crates/xtask/templates/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv";
const OUTPUT_DIR: &str = "target/lint_stubs";
const STUB: &str = "RM_IHPSG13_1P_64x16_c2.sv";

/// Reports why the lint stub template could not be copied into Cargo's target directory.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GenerateError {
    /// The output directory could not be created.
    #[error("create {}", .path.display())]
    CreateOutputDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// The template could not be copied to the generated stub.
    #[error("copy lint stub template {} to {}", .from.display(), .to.display())]
    CopyTemplate {
        from: PathBuf,
        to: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Copies the tracked port-only stub template into Cargo's disposable target directory.
pub(crate) fn generate(root: &Path) -> Result<(), GenerateError> {
    let template = root.join(TEMPLATE);
    let output_dir = root.join(OUTPUT_DIR);
    fs::create_dir_all(&output_dir).map_err(|source| GenerateError::CreateOutputDir {
        path: output_dir.clone(),
        source,
    })?;
    let output = output_dir.join(STUB);
    fs::copy(&template, &output).map_err(|source| GenerateError::CopyTemplate {
        from: template,
        to: output.clone(),
        source,
    })?;
    println!("generated {}", output.display());
    Ok(())
}
