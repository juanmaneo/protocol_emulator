// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use super::verdict;

#[test]
fn classifies_matrix_agreement() {
    for (result, status, expected) in [
        ("gate=pass built=pass tested=pass", true, "accepted"),
        ("gate=fail built=fail tested=fail", true, "rejected"),
        ("gate=fail built=pass tested=fail", true, "DISAGREE"),
        ("gate=pass built=pass tested=pass", false, "no-result"),
        ("", true, "no-result"),
    ] {
        assert_eq!(verdict(result, status).0, expected);
    }
}
