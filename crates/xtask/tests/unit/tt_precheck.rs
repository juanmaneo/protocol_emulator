// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use xtask::tt_precheck::Stage;

#[test]
fn stage_names_select_only_supported_precheck_stages() {
    assert_eq!(Stage::from_args(&[]), Some(Stage::All));
    assert_eq!(Stage::from_args(&["pdk".to_owned()]), Some(Stage::Pdk));
    assert_eq!(Stage::from_args(&["build".to_owned()]), Some(Stage::Build));
    assert_eq!(
        Stage::from_args(&["precheck".to_owned()]),
        Some(Stage::Precheck)
    );
    assert_eq!(Stage::from_args(&["harden".to_owned()]), None);
    assert_eq!(
        Stage::from_args(&["build".to_owned(), "precheck".to_owned()]),
        None
    );
}
