// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::Context;
use crate::{Error, Result};

use crate::lint_stubs;
use crate::tools::{Scratch, clean};

const WARNINGS: &[&str] = &["warning"];
const LINT_STUB: &str = "target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv";

pub(crate) fn run(root: &Path) -> Result<()> {
    lint_stubs::generate(root)?;
    let scratch = Scratch::new(root, "hdl-check")?;
    let pdk_stub = root.join(LINT_STUB);
    let mut checked = 0;

    let veryl_sources = source_files(&root.join("veryl/src"), "veryl")?;
    if veryl_sources.is_empty() {
        println!("skipped Veryl: no sources in veryl/src");
    } else {
        let veryl = root.join("veryl");
        clean(
            Command::new("veryl").arg("build").current_dir(&veryl),
            WARNINGS,
            true,
        )?;
        let filelist = veryl.join("protocol_emulator.f");
        let filelist_text = fs::read_to_string(&filelist)
            .with_context(|| format!("read Veryl file list {}", filelist.display()))?;
        let files: Vec<PathBuf> = filelist_text
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| PathBuf::from(line.trim()))
            .collect();
        check_negedge("Veryl", &files)?;
        for file in &files {
            let text =
                fs::read_to_string(file).with_context(|| format!("read {}", file.display()))?;
            if text.lines().any(|line| line.starts_with("module ")) {
                let top = file.file_stem().ok_or(Error::MissingModuleName {
                    description: "Veryl source path has no file stem",
                })?;
                clean(
                    Command::new("verilator")
                        .current_dir(root)
                        .args([
                            OsStr::new("--lint-only"),
                            OsStr::new("-Wall"),
                            OsStr::new("--top-module"),
                        ])
                        .arg(top)
                        .args(&files)
                        .arg(&pdk_stub),
                    WARNINGS,
                    true,
                )
                .with_context(|| format!("lint Veryl module {}", top.to_string_lossy()))?;
            }
        }
        checked += 1;
    }

    let spade_sources = source_files(&root.join("spade/src"), "spade")?;
    if spade_sources.is_empty() {
        println!("skipped Spade: no sources in spade/src");
    } else {
        let spade_output = scratch.path().join("spade.sv");
        clean(
            Command::new("spade")
                .current_dir(root)
                .arg("-o")
                .arg(&spade_output)
                .args(&spade_sources),
            WARNINGS,
            true,
        )?;
        let generated = fs::read_to_string(&spade_output)
            .with_context(|| format!("read Spade output {}", spade_output.display()))?;
        check_negedge("Spade", std::slice::from_ref(&spade_output))?;
        let module_dir = scratch.path().join("spade");
        fs::create_dir_all(&module_dir)
            .with_context(|| format!("create {}", module_dir.display()))?;
        split_spade_modules(&generated, &module_dir)?;
        let entities = spade_entities(&spade_sources)?;
        for entity in entities {
            let module_file = module_dir.join(format!("{entity}.sv"));
            clean(
                Command::new("verilator")
                    .current_dir(root)
                    .args(["--lint-only", "-Wall", "--top-module", &entity, "-y"])
                    .arg(&module_dir)
                    .arg(&module_file),
                WARNINGS,
                true,
            )
            .with_context(|| format!("lint Spade entity {entity}"))?;
        }
        checked += 1;
    }

    if checked == 0 {
        println!("no HDL sources yet: nothing checked");
        return Ok(());
    }
    println!("Veryl and Spade compile and lint warning-free ({checked} design(s) checked)");
    Ok(())
}

fn source_files(directory: &Path, extension: &str) -> Result<Vec<PathBuf>> {
    if !directory.exists() {
        return Ok(Vec::new());
    }
    let mut files = fs::read_dir(directory)
        .with_context(|| format!("read directory {}", directory.display()))?
        .filter_map(|entry| match entry {
            Ok(entry) if entry.path().extension() == Some(OsStr::new(extension)) => {
                Some(Ok(entry.path()))
            }
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        })
        .collect::<std::io::Result<Vec<_>>>()?;
    files.sort();
    Ok(files)
}

fn check_negedge(name: &str, paths: &[PathBuf]) -> Result<()> {
    for path in paths {
        let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        if let Some((line, _)) = text
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains("negedge"))
        {
            return Err(Error::HdlNegedge {
                name: name.to_owned(),
                path: path.clone(),
                line: line + 1,
            });
        }
    }
    Ok(())
}

fn split_spade_modules(generated: &str, directory: &Path) -> Result<()> {
    let mut preamble = String::new();
    let mut module_name: Option<String> = None;
    let mut module_text = String::new();
    let mut seen_module = false;
    for line in generated.lines() {
        if line.starts_with("module ") {
            let name = line
                .split_whitespace()
                .nth(1)
                .ok_or(Error::MissingModuleName {
                    description: "Spade generated a module declaration without a name",
                })?
                .trim_start_matches('\\')
                .to_owned();
            module_name = Some(name);
            seen_module = true;
            module_text.clear();
            module_text.push_str(&preamble);
            module_text.push_str(line);
            module_text.push('\n');
        } else if let Some(name) = module_name.as_ref() {
            module_text.push_str(line);
            module_text.push('\n');
            if line.starts_with("endmodule") {
                let path = directory.join(format!("{name}.sv"));
                fs::write(&path, &module_text)
                    .with_context(|| format!("write Spade module {}", path.display()))?;
                module_name = None;
                module_text.clear();
            }
        } else if !seen_module {
            preamble.push_str(line);
            preamble.push('\n');
        }
    }
    if let Some(name) = module_name {
        let path = directory.join(format!("{name}.sv"));
        fs::write(&path, module_text)
            .with_context(|| format!("write Spade module {}", path.display()))?;
    }
    Ok(())
}

fn spade_entities(sources: &[PathBuf]) -> Result<Vec<String>> {
    let mut entities = Vec::new();
    for path in sources {
        let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("entity ") {
                let name: String = rest
                    .chars()
                    .take_while(|character| character.is_ascii_alphanumeric() || *character == '_')
                    .collect();
                if !name.is_empty() {
                    entities.push(name);
                }
            }
        }
    }
    Ok(entities)
}
