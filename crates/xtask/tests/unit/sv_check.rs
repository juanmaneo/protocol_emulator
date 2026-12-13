// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use xtask::Task;

#[test]
fn sv_check_parser_uses_default_cycles_and_accepts_one_override() {
    assert_eq!(
        Task::parse(&["sv-check".to_owned()]),
        Some(Task::SvCheck("200".to_owned()))
    );
    assert_eq!(
        Task::parse(&["sv-check".to_owned(), "50".to_owned()]),
        Some(Task::SvCheck("50".to_owned()))
    );
    assert_eq!(
        Task::parse(&["sv-check".to_owned(), "50".to_owned(), "extra".to_owned()]),
        None
    );
}
