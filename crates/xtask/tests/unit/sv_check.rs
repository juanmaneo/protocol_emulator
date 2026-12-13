// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use super::{IMEM_WORDS, padded_listing, pass_line};

#[test]
fn pads_listings_and_rejects_invalid_input() {
    let padded = padded_listing("1234 # comment\n\nabcd E000\n").unwrap();
    assert!(padded.starts_with("1234\nABCD\nE000\n"));
    assert_eq!(padded.lines().count(), IMEM_WORDS);
    assert!(padded_listing("Z000").is_err());
    assert!(padded_listing(&"E000\n".repeat(IMEM_WORDS + 1)).is_err());
}

#[test]
fn pass_must_be_an_exact_line() {
    assert!(pass_line(b"trace\nPASS\n"));
    assert!(!pass_line(b"not PASS\nPASS extra\n"));
}
