// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

// Integration fixtures use assertions to report setup failures directly.
#![allow(clippy::expect_used, clippy::panic)]

#[path = "unit/benchmark.rs"]
mod benchmark;
mod common;
#[path = "unit/compiler_matrix.rs"]
mod compiler_matrix;
#[path = "unit/lib.rs"]
mod lib;
#[path = "unit/lint_stubs.rs"]
mod lint_stubs;
#[path = "unit/sv_check.rs"]
mod sv_check;
#[path = "unit/tt_precheck.rs"]
mod tt_precheck;
