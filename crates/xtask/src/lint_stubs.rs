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
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{OUTPUT_DIR, STUB, TEMPLATE, generate};

    #[test]
    fn generates_stub_under_target_from_tracked_template() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("xtask-lint-stubs-{}-{id}", std::process::id()));
        let template = root.join(TEMPLATE);
        fs::create_dir_all(template.parent().expect("template parent")).expect("template dir");
        fs::write(&template, "module lint_stub; endmodule\n").expect("write template");

        generate(&root).expect("generate lint stub");
        let generated = root.join(OUTPUT_DIR).join(STUB);
        assert_eq!(
            fs::read_to_string(generated).expect("read generated stub"),
            "module lint_stub; endmodule\n"
        );

        fs::remove_dir_all(&root).expect("remove test root");
    }

    #[test]
    fn second_generation_replaces_stale_output() {
        let root =
            std::env::temp_dir().join(format!("xtask-lint-stubs-repeat-{}", std::process::id()));
        let template = root.join(TEMPLATE);
        fs::create_dir_all(template.parent().expect("template parent")).expect("template dir");
        fs::write(&template, "module lint_stub; endmodule\n").expect("write template");
        let output = root.join(OUTPUT_DIR).join(STUB);
        fs::create_dir_all(output.parent().expect("output parent")).expect("output dir");
        fs::write(&output, "stale\n").expect("write stale output");

        generate(&root).expect("regenerate lint stub");
        assert_eq!(
            fs::read_to_string(&output).expect("read generated stub"),
            "module lint_stub; endmodule\n"
        );

        fs::remove_dir_all(root).expect("remove test root");
    }

    #[test]
    fn output_location_is_relative_to_the_workspace_target_directory() {
        assert!(Path::new(OUTPUT_DIR).starts_with("target"));
    }
}
