// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use super::*;

fn settings(entries: &[(&str, &str)]) -> Settings {
    let entries: Vec<(String, String)> = entries
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    Settings::from_lookup(Path::new("/repo"), move |key| {
        entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    })
}

#[test]
fn stage_names_select_the_stages() {
    let words = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    assert_eq!(Stage::from_args(&[]), Some(Stage::All));
    assert_eq!(Stage::from_args(&words(&["build"])), Some(Stage::Build));
    assert_eq!(
        Stage::from_args(&words(&["precheck"])),
        Some(Stage::Precheck)
    );
    assert_eq!(Stage::from_args(&words(&["harden"])), None);
    assert_eq!(Stage::from_args(&words(&["build", "precheck"])), None);
}

#[test]
fn defaults_keep_the_pins_under_target() {
    let s = settings(&[]);
    assert_eq!(s.venv, Path::new("/repo/target/tt-venv-3.11.14"));
    assert_eq!(s.build, Path::new("/repo/target/tt-build"));
    assert_eq!(s.tools, Path::new("/repo/target/tt-support-tools"));
    assert_eq!(s.pdk_root, Path::new("/repo/target/pdk"));
    assert_eq!(s.tools_commit, TOOLS_COMMIT);
    assert_eq!(s.pdk_commit, PDK_COMMIT);
    assert_eq!(s.librelane_version, LIBRELANE_VERSION);
    assert_eq!(s.engine, "docker");
    assert!(!s.no_docker);
}

#[test]
fn relative_directories_resolve_under_the_root_and_absolute_ones_stay() {
    let s = settings(&[
        ("TT_BUILD_DIR", "scratch/build"),
        ("TT_VENV_DIR", "/opt/venv"),
    ]);
    assert_eq!(s.build, Path::new("/repo/scratch/build"));
    assert_eq!(s.venv, Path::new("/opt/venv"));
}

#[test]
fn only_the_value_one_disables_docker_for_librelane() {
    assert!(settings(&[("TT_LIBRELANE_NO_DOCKER", "1")]).no_docker);
    assert!(!settings(&[("TT_LIBRELANE_NO_DOCKER", "0")]).no_docker);
}
