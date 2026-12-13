// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use xtask::workspace_root;

#[test]
fn workspace_root_holds_the_workspace_manifest() {
    let root = workspace_root().expect("workspace root");
    let manifest = fs::read_to_string(root.join("Cargo.toml")).expect("workspace manifest");
    assert!(manifest.contains("[workspace]"));
    assert!(root.join("crates/xtask/Cargo.toml").is_file());
}
