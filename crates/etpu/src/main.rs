// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs an operation file through the eTPU model and prints one line per clock. With `--hex`, it
//! also writes the operations and the expected outputs as `$readmemh` files for `tb/tb_etpu.sv`.

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use etpu::{Etpu, Op, Output, parse_ops};

const USAGE: &str = "usage: etpu <ops-file> [--hex <dir>]";

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    let (ops_path, hex_dir) = match args.as_slice() {
        [ops] => (ops, None),
        [ops, flag, dir] if flag == "--hex" => (ops, Some(PathBuf::from(dir))),
        _ => return Err(USAGE.to_string()),
    };
    let text = fs::read_to_string(ops_path).map_err(|e| format!("{ops_path}: {e}"))?;
    let ops = parse_ops(&text)?;

    let mut model = Etpu::default();
    let mut hex_ops = String::new();
    let mut hex_expected = String::new();
    for (cycle, op) in ops.iter().enumerate() {
        let out = model.step(*op);
        println!("{cycle} {} {}", describe(*op), format_output(out));
        hex_ops.push_str(&format!(
            "{:05X}\n",
            (u32::from(op.code()) << 16) | u32::from(op.data())
        ));
        hex_expected.push_str(&format!(
            "{:09X}\n",
            (u64::from(out.valid) << 32) | u64::from(out.data)
        ));
    }

    if let Some(dir) = hex_dir {
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        fs::write(dir.join("ops.hex"), hex_ops).map_err(|e| e.to_string())?;
        fs::write(dir.join("expected.hex"), hex_expected).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn describe(op: Op) -> String {
    match op {
        Op::Nop => "nop    0000".to_string(),
        Op::Load(word) => format!("load   {word:04X}"),
        Op::Stream(word) => format!("stream {word:04X}"),
        Op::Read => "read   0000".to_string(),
    }
}

fn format_output(out: Output) -> String {
    format!("valid={} data={:08X}", u8::from(out.valid), out.data)
}
