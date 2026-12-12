// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

#[path = "../src/backtrace_archive.rs"]
mod backtrace_archive;

fn main() -> std::io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [source, output] = args.as_slice() else {
        return Err(std::io::Error::other(
            "usage: backtrace <gcc-source-root> <output-dir>",
        ));
    };
    backtrace_archive::build(source.as_ref(), output.as_ref())
}
