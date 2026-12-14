// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

#[path = "../src/backtrace_archive.rs"]
mod backtrace_archive;

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [source, output] = args.as_slice() else {
        eprintln!("usage: backtrace <gcc-source-root> <output-dir>");
        return std::process::ExitCode::FAILURE;
    };
    match backtrace_archive::build(source.as_ref(), output.as_ref()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            let mut cause = std::error::Error::source(&error);
            while let Some(source) = cause {
                eprintln!("caused by: {source}");
                cause = source.source();
            }
            std::process::ExitCode::FAILURE
        }
    }
}
