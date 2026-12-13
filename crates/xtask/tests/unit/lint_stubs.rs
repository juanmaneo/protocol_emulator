// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use crate::common::Scratch;
use xtask::Task;

#[test]
fn lint_stubs_task_replaces_stale_output_with_the_tracked_template() {
    let scratch = Scratch::new("lint-stubs").expect("scratch repository");
    let template = "module lint_stub; endmodule\n";
    scratch
        .write(
            "crates/xtask/templates/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv",
            template,
        )
        .expect("tracked template");
    scratch
        .write(
            "target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv",
            "stale output\n",
        )
        .expect("stale output");

    Task::LintStubs
        .run(scratch.root())
        .expect("generate lint stub");

    let generated = std::fs::read_to_string(
        scratch
            .root()
            .join("target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv"),
    )
    .expect("generated lint stub");
    assert_eq!(generated, template);
}
