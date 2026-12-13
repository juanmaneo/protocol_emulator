// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

const TEMPLATE: &str = "crates/xtask/templates/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv";
const OUTPUT_DIR: &str = "target/lint_stubs";
const STUB: &str = "RM_IHPSG13_1P_64x16_c2.sv";

/// Copies the tracked port-only stub template into Cargo's disposable target directory.
pub(crate) fn generate(root: &Path) -> Result<()> {
    let template = root.join(TEMPLATE);
    let output_dir = root.join(OUTPUT_DIR);
    fs::create_dir_all(&output_dir).with_context(|| format!("create {}", output_dir.display()))?;
    let output = output_dir.join(STUB);
    fs::copy(&template, &output).with_context(|| {
        format!(
            "copy lint stub template {} to {}",
            template.display(),
            output.display()
        )
    })?;
    println!("generated {}", output.display());
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/lint_stubs.rs"]
mod tests;
