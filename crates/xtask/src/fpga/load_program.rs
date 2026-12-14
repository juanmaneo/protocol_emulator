// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Loads an Arty A7 program and optional eFPGA configurations over its USB-UART.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::error::Context;
use crate::{Error, Result};
use nix::fcntl::{OFlag, open};
use nix::sys::stat::Mode;
use nix::sys::termios::{
    BaudRate, ControlFlags, SetArg, cfmakeraw, cfsetispeed, cfsetospeed, tcdrain, tcgetattr,
    tcsetattr,
};

const IMEM_WORDS: usize = 64;
const NOP: u16 = 0xe000;
const CONFIG_BYTES: usize = 22;
const DEFAULT_PORT: &str = "/dev/ttyUSB1";
const IMEM_COMMAND: u8 = 0x00;
const EFPGA_COMMAND: u8 = 0x10;
const VIEW_COMMAND: u8 = 0x20;
const USAGE: &str = "usage: cargo xtask fpga-load [--port PORT] [--efpga BRIDGE=FILE]... [--view N] [--dump FILE] <program>";

struct Options {
    program: PathBuf,
    port: PathBuf,
    dump: Option<PathBuf>,
    view: Option<u8>,
    efpga: BTreeMap<u8, Vec<u8>>,
}

pub(crate) fn run(arguments: &[String]) -> Result<()> {
    let Some(options) = parse_options(arguments)? else {
        return Ok(());
    };
    let words = read_words(&options.program)?;
    let stream = build_stream(&words, &options.efpga, options.view);
    if let Some(dump_path) = options.dump {
        fs::write(&dump_path, &stream)
            .with_context(|| format!("write stream to {}", dump_path.display()))?;
        println!("wrote {} bytes to {}", stream.len(), dump_path.display());
        return Ok(());
    }

    println!(
        "SW3 must be up: sending {} bytes to {} at 115200 8N1",
        stream.len(),
        options.port.display()
    );
    send(&options.port, &stream)?;
    println!("done: set SW3 down to run the brick (BTN0 restarts it and clears eFPGA configs)");
    Ok(())
}

fn parse_options(arguments: &[String]) -> Result<Option<Options>> {
    let mut port = PathBuf::from(DEFAULT_PORT);
    let mut dump = None;
    let mut view = None;
    let mut efpga = BTreeMap::new();
    let mut program = None;
    let mut positional_only = false;
    let mut argument_index = 0;

    while let Some(argument) = arguments.get(argument_index) {
        if !positional_only {
            let option = argument
                .split_once('=')
                .map_or(argument.as_str(), |(option, _)| option);
            match option {
                "-h" | "--help" => {
                    println!(
                        "{USAGE}\n\nLoads a 64-word IMEM image and optional eFPGA configurations over the Arty USB-UART."
                    );
                    return Ok(None);
                }
                "--" => {
                    positional_only = true;
                    argument_index += 1;
                    continue;
                }
                "--port" => {
                    port = PathBuf::from(option_value(
                        arguments,
                        &mut argument_index,
                        argument,
                        "--port",
                    )?);
                }
                "--dump" => {
                    dump = Some(PathBuf::from(option_value(
                        arguments,
                        &mut argument_index,
                        argument,
                        "--dump",
                    )?));
                }
                "--view" => {
                    let value = option_value(arguments, &mut argument_index, argument, "--view")?;
                    let parsed = value.parse::<u8>().with_context(|| {
                        format!("--view must be between 0 and 15, not {value:?}")
                    })?;
                    if parsed > 15 {
                        return Err(Error::ViewRange { value: parsed });
                    }
                    view = Some(parsed);
                }
                "--efpga" => {
                    let value = option_value(arguments, &mut argument_index, argument, "--efpga")?;
                    let (bridge_text, config_path) =
                        value.split_once('=').ok_or_else(|| Error::EfpgaOption {
                            value: value.clone(),
                        })?;
                    if config_path.is_empty() {
                        return Err(Error::EfpgaOption {
                            value: value.clone(),
                        });
                    }
                    let bridge = match bridge_text {
                        "0" => 0,
                        "1" => 1,
                        "2" => 2,
                        "3" => 3,
                        _ => {
                            return Err(Error::EfpgaOption {
                                value: value.clone(),
                            });
                        }
                    };
                    let config = read_efpga(Path::new(config_path))?;
                    efpga.insert(bridge, config);
                }
                _ if argument.starts_with('-') => {
                    return Err(Error::UnknownLoadOption {
                        argument: argument.clone(),
                    });
                }
                _ => set_program(&mut program, argument)?,
            }
        } else {
            set_program(&mut program, argument)?;
        }
        argument_index += 1;
    }

    let program_path = program.ok_or(Error::MissingProgram)?;
    Ok(Some(Options {
        program: program_path,
        port,
        dump,
        view,
        efpga,
    }))
}

fn option_value(
    arguments: &[String],
    argument_index: &mut usize,
    argument: &str,
    option: &str,
) -> Result<String> {
    if let Some(value) = argument.strip_prefix(&format!("{option}=")) {
        if value.is_empty() {
            return Err(Error::MissingOptionValue {
                option: option.to_owned(),
            });
        }
        return Ok(value.to_owned());
    }
    *argument_index += 1;
    let value = arguments
        .get(*argument_index)
        .ok_or_else(|| Error::MissingOptionValue {
            option: option.to_owned(),
        })?;
    if value.starts_with('-') {
        return Err(Error::InvalidOptionValue {
            option: option.to_owned(),
            value: value.clone(),
        });
    }
    Ok(value.clone())
}

fn set_program(program: &mut Option<PathBuf>, argument: &str) -> Result<()> {
    if program.is_some() {
        return Err(Error::MultiplePrograms);
    }
    *program = Some(PathBuf::from(argument));
    Ok(())
}

fn read_words(path: &Path) -> Result<Vec<u16>> {
    let source = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let mut words = Vec::new();
    for (line_index, line) in source.lines().enumerate() {
        let source_text = line
            .split_once('#')
            .map_or(line, |(before_comment, _)| before_comment);
        let word_text = source_text.trim();
        if word_text.is_empty() {
            continue;
        }
        let digits = hex_digits(word_text);
        let value = u32::from_str_radix(digits, 16).with_context(|| {
            format!(
                "{}:{}: not a hex word: {word_text:?}",
                path.display(),
                line_index + 1
            )
        })?;
        if value > u32::from(u16::MAX) {
            return Err(Error::WordRange {
                path: path.to_owned(),
                line: line_index + 1,
                word: word_text.to_owned(),
                bits: 16,
            });
        }
        words.push(u16::try_from(value)?);
    }
    if words.len() > IMEM_WORDS {
        return Err(Error::ProgramSize {
            path: path.to_owned(),
            words: words.len(),
            capacity: IMEM_WORDS,
        });
    }
    words.resize(IMEM_WORDS, NOP);
    Ok(words)
}

fn read_efpga(path: &Path) -> Result<Vec<u8>> {
    let source = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let mut values = Vec::new();
    for (line_index, line) in source.lines().enumerate() {
        let source_text = line
            .split_once('#')
            .map_or(line, |(before_comment, _)| before_comment);
        for token in source_text.split_whitespace() {
            let digits = hex_digits(token);
            let value = u32::from_str_radix(digits, 16).with_context(|| {
                format!(
                    "{}:{}: not a hex byte: {token:?}",
                    path.display(),
                    line_index + 1
                )
            })?;
            if value > u32::from(u8::MAX) {
                return Err(Error::WordRange {
                    path: path.to_owned(),
                    line: line_index + 1,
                    word: token.to_owned(),
                    bits: 8,
                });
            }
            values.push(u8::try_from(value)?);
        }
    }
    if values.len() != CONFIG_BYTES {
        return Err(Error::EfpgaSize {
            path: path.to_owned(),
            bytes: values.len(),
            expected: CONFIG_BYTES,
        });
    }
    Ok(values)
}

fn hex_digits(value: &str) -> &str {
    value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value)
}

fn build_stream(words: &[u16], efpga: &BTreeMap<u8, Vec<u8>>, view: Option<u8>) -> Vec<u8> {
    let mut stream = Vec::new();
    if let Some(selected_view) = view {
        stream.push(VIEW_COMMAND | selected_view);
    }
    for (bridge, config) in efpga {
        stream.push(EFPGA_COMMAND | bridge);
        stream.extend(config);
    }
    stream.push(IMEM_COMMAND);
    for word in words {
        stream.extend(word.to_be_bytes());
    }
    stream
}

fn send(port_path: &Path, stream: &[u8]) -> Result<()> {
    let descriptor = open(port_path, OFlag::O_RDWR | OFlag::O_NOCTTY, Mode::empty())
        .with_context(|| format!("open serial port {}", port_path.display()))?;
    let mut serial = File::from(descriptor);
    let mut settings = tcgetattr(&serial)
        .with_context(|| format!("read serial settings from {}", port_path.display()))?;
    cfmakeraw(&mut settings);
    settings.control_flags.remove(
        ControlFlags::CSIZE | ControlFlags::PARENB | ControlFlags::CSTOPB | ControlFlags::CRTSCTS,
    );
    settings
        .control_flags
        .insert(ControlFlags::CS8 | ControlFlags::CREAD | ControlFlags::CLOCAL);
    cfsetispeed(&mut settings, BaudRate::B115200)
        .with_context(|| format!("set input speed on {}", port_path.display()))?;
    cfsetospeed(&mut settings, BaudRate::B115200)
        .with_context(|| format!("set output speed on {}", port_path.display()))?;
    tcsetattr(&serial, SetArg::TCSANOW, &settings)
        .with_context(|| format!("configure serial port {}", port_path.display()))?;
    serial
        .write_all(stream)
        .with_context(|| format!("write to serial port {}", port_path.display()))?;
    tcdrain(&serial).with_context(|| format!("wait for {} to drain", port_path.display()))?;
    Ok(())
}
