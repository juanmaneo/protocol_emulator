// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Each `examples/<name>.asm` must assemble to exactly the words listed in
//! `examples/<name>.hex`. After editing a source, run `cargo xtask examples <name>`.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator_testkit as testkit;

use testkit::{example_names, example_path, hex_words, program};

#[test]
fn hex_listings_match_their_sources() {
    let names = example_names("asm");
    assert!(!names.is_empty(), "no examples/*.asm found");
    for name in names {
        assert_eq!(
            hex_words(&name),
            program(&name),
            "examples/{name}.hex is stale; run `cargo xtask examples {name}`"
        );
    }
}

/// A listing without a source cannot be regenerated, so it must not live in examples/.
/// Words that the assembler cannot write as an instruction go in the source as `.word`.
#[test]
fn every_hex_listing_has_a_source() {
    for name in example_names("hex") {
        assert!(
            example_path(&name, "asm").exists(),
            "examples/{name}.hex has no source; add examples/{name}.asm or remove the listing"
        );
    }
}
