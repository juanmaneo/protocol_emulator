// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use super::{benchmark_command, quote_argument};
use std::path::Path;

#[test]
fn command_arguments_are_quoted_for_hyperfine_without_a_shell() {
    assert_eq!(
        benchmark_command(
            Path::new("/tmp/build app"),
            Path::new("examples/toggle.hex"),
            42
        ),
        "\"/tmp/build app\" \"examples/toggle.hex\" 42"
    );
    assert_eq!(quote_argument("a\\b\"c"), "\"a\\\\b\\\"c\"");
}
