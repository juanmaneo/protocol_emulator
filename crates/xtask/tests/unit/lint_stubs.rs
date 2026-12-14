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

#[test]
fn lint_stubs_task_generates_from_the_checkout_template() {
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("workspace root");
    let template = "crates/xtask/templates/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv";
    let contents = std::fs::read_to_string(checkout.join(template))
        .expect("checkout template and any symlink target must exist");
    let scratch = Scratch::new("lint-stubs-checkout").expect("scratch repository");
    scratch
        .write(template, &contents)
        .expect("copy checkout template");

    Task::LintStubs
        .run(scratch.root())
        .expect("generate from checkout template");

    let generated = std::fs::read_to_string(
        scratch
            .root()
            .join("target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv"),
    )
    .expect("generated lint stub");
    assert_eq!(
        generated, contents,
        "generated stub must match the checkout template"
    );
}

#[test]
fn lint_stubs_task_reports_a_missing_template() {
    let scratch = Scratch::new("lint-stubs-missing").expect("scratch repository");

    let error = Task::LintStubs
        .run(scratch.root())
        .expect_err("a missing template is an error");

    assert!(
        matches!(
            error,
            xtask::Error::LintStubs(xtask::LintStubError::CopyTemplate { .. })
        ),
        "unexpected error: {error:#}"
    );
}

#[test]
fn lint_stubs_task_reports_an_output_directory_that_is_a_file() {
    let scratch = Scratch::new("lint-stubs-blocked").expect("scratch repository");
    scratch
        .write("target/lint_stubs", "not a directory\n")
        .expect("blocking file");

    let error = Task::LintStubs
        .run(scratch.root())
        .expect_err("a file in place of the output directory is an error");

    assert!(
        matches!(
            error,
            xtask::Error::LintStubs(xtask::LintStubError::CreateOutputDir { .. })
        ),
        "unexpected error: {error:#}"
    );
}
