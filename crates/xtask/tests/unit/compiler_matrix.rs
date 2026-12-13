// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use crate::common::Scratch;
use xtask::Task;

#[test]
fn compiler_matrix_rejects_an_unknown_row_before_running_a_container() {
    let scratch = Scratch::new("compiler-matrix-invalid").expect("scratch repository");
    let error = Task::CompilerMatrix(vec!["unknown-row".to_owned()])
        .run(scratch.root())
        .expect_err("unknown matrix row must fail");
    assert!(
        error.to_string().contains("unknown compiler matrix row"),
        "{error:#}"
    );
}
