// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs an operation file through the eTPU model and prints one line per clock. Each line shows
//! the operation on that clock and the output after it. The RTL registers the operation port, so
//! the output on a line reflects the operation on the line before. With `--hex`, it also writes the
//! operations and the expected outputs as `$readmemh` files for `tb/tb_etpu.sv`. `--acc-width`
//! sets the accumulator width, which must match the `ACC_W` that the RTL is simulated with.

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use etpu::{DEFAULT_ACC_W, Etpu, Op, Output, parse_ops};

const USAGE: &str = "usage: etpu <ops-file> [--acc-width <bits>] [--hex <dir>]";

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
    let mut args = args.into_iter();
    let ops_path = args.next().ok_or(USAGE)?;
    let mut acc_w = DEFAULT_ACC_W;
    let mut hex_dir = None;
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(USAGE)?;
        match flag.as_str() {
            "--acc-width" => acc_w = value.parse().map_err(|_| width_error(&value))?,
            "--hex" => hex_dir = Some(PathBuf::from(value)),
            _ => return Err(USAGE.to_string()),
        }
    }
    let mut model = Etpu::with_acc_width(acc_w).ok_or_else(|| width_error(&acc_w.to_string()))?;

    let text = fs::read_to_string(&ops_path).map_err(|e| format!("{ops_path}: {e}"))?;
    let ops = parse_ops(&text)?;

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

fn width_error(value: &str) -> String {
    format!("--acc-width must be 8 to 32, not {value}")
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
