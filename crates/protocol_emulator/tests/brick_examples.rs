// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs the protocol examples on the full brick and on the 8-bit CPU with the same pins_in in
//! every cycle, and compares pins_out and pc cycle by cycle. The brick's CPU is the 32-bit CPU,
//! so a difference here shows where a program depends on the width of its registers.
//!
//! Each stimulus below is the one that the matching `proto_*.rs` test uses. Those tests keep their
//! models private, so the models are copied here without the event logs, which the pins do not use.
//! The comparison covers all of pins_out. No example differs only in pins that its protocol leaves
//! unused, so a mask would only hide real differences.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use protocol_emulator::brick::Brick;
use protocol_emulator::cpu::{Cpu, DataMemory};
use testkit::bus::{Condition, Lines};
use testkit::{BIT, FRAME, loaded_cpu, program};

/// Holds what one machine shows after a cycle: pins_out, pc, the flags as (zero, carry) and the
/// eight registers. Registers are written back a few cycles after the flags change, so a test that
/// reads the state at a split uses the flags, and reads registers only where they have settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snapshot {
    pins_out: u8,
    pc: u8,
    flags: (bool, bool),
    regs: [u32; 8],
}

/// Returns the snapshot of a CPU, whether it is the 8-bit CPU or the brick's 32-bit CPU.
fn snapshot<const SLICES: usize, M: DataMemory>(cpu: &Cpu<SLICES, M>) -> Snapshot {
    Snapshot {
        pins_out: cpu.pins_out(),
        pc: cpu.pc(),
        flags: cpu.flags(),
        regs: std::array::from_fn(|r| cpu.reg(r as u8)),
    }
}

/// Holds the first cycle (1-based) where pins_out or pc differ, with both machines at that cycle.
#[derive(Debug, PartialEq, Eq)]
struct Split {
    cycle: usize,
    cpu2: Snapshot,
    brick: Snapshot,
}

/// Holds what the two machines showed over a whole run.
#[derive(Debug)]
struct Comparison {
    /// Holds the first cycle where pins_out or pc differ.
    first_split: Option<Split>,
    /// Holds the first cycle where pins_out differs. It can come after `first_split`, when only
    /// pc has diverged before that.
    first_pins: Option<usize>,
    /// Counts the cycles where the 8-bit CPU's pins_out changes, so a run that never moves the
    /// pins cannot pass as a match.
    pin_changes: usize,
}

/// Runs `words` for `cycles` cycles on `Cpu<2>` and on the brick, with the same pins_in in each
/// cycle. `peer(n, pins_out)` gives the input pins for cycle `n + 1`, from the 8-bit CPU's
/// pins_out, as `run_closed_loop` does.
fn compare(words: &[u16], cycles: usize, mut peer: impl FnMut(usize, u8) -> u8) -> Comparison {
    let mut cpu2 = loaded_cpu(words);
    let mut brick = Brick::new();
    brick.load(words).expect("program fits instruction memory");
    let mut pins_in = peer(0, 0);
    cpu2.set_pins_in(pins_in);
    brick.set_pins_in(pins_in);
    let mut result = Comparison {
        first_split: None,
        first_pins: None,
        pin_changes: 0,
    };
    let mut last_pins = cpu2.pins_out();
    for cycle in 1..=cycles {
        cpu2.step().expect("no trap expected");
        brick.step().expect("no trap expected");
        let reference = snapshot(&cpu2);
        let actual = snapshot(brick.cpu());
        if reference.pins_out != actual.pins_out && result.first_pins.is_none() {
            result.first_pins = Some(cycle);
        }
        if (reference.pins_out, reference.pc) != (actual.pins_out, actual.pc)
            && result.first_split.is_none()
        {
            result.first_split = Some(Split {
                cycle,
                cpu2: reference,
                brick: actual,
            });
        }
        result.pin_changes += usize::from(reference.pins_out != last_pins);
        last_pins = reference.pins_out;
        pins_in = peer(cycle, reference.pins_out);
        cpu2.set_pins_in(pins_in);
        brick.set_pins_in(pins_in);
    }
    result
}

/// Holds the cycles of the camera_link trace: the start-up cycles and six periods.
const CAMERA_LINK_CYCLES: usize = 5 + 6 * 42;
/// Holds the cycles of the usb_ls trace, as in proto_usb_ls.rs.
const USB_LS_CYCLES: usize = 1350;
/// Holds the cycles of the USB full-speed token, SOF, data and handshake traces, as in proto_usb_fs.rs.
const USB_FS_CYCLES: usize = 400;
/// Holds the cycles of the uart_tx trace: the first frame starts at cycle 22, then eleven frames.
const UART_TX_CYCLES: usize = 22 + 11 * FRAME;

/// Holds the bytes that rs232_echo receives, as in proto_rs232.rs.
const RS232_BYTES: [u8; 6] = [0x00, 0xFF, 0x55, 0xA5, 0x80, 0x01];
/// Holds the cycle (1-based) of the first RXD start bit, and the spacing between frame starts.
const RS232_FIRST_START: usize = 100;
const RS232_SPACING: usize = 4 * FRAME;
const RS232_CYCLES: usize = RS232_FIRST_START + RS232_BYTES.len() * RS232_SPACING;

/// Returns the level of RXD in `cycle` (1-based) for `RS232_BYTES`. The order inside a frame is
/// start bit, eight data bits least significant first, then stop bit.
const fn rxd(cycle: usize) -> u8 {
    let Some(offset) = cycle.checked_sub(RS232_FIRST_START) else {
        return 1;
    };
    let (index, within) = (offset / RS232_SPACING, offset % RS232_SPACING);
    if index >= RS232_BYTES.len() || within >= FRAME {
        return 1;
    }
    let byte = RS232_BYTES[index];
    match within / BIT {
        0 => 0,
        slot @ 1..=8 => (byte >> (slot - 1)) & 1,
        _ => 1,
    }
}

/// Holds the DAV line on pins_out, pin 7, and the NRFD and NDAC lines on pins_in, pins 0 and 1.
const GPIB_DAV: u8 = 0x80;
const GPIB_NRFD: u8 = 0x01;
const GPIB_NDAC: u8 = 0x02;
/// Holds the listener's reply delays in cycles, as PROMPT in proto_gpib.rs.
const GPIB_ACCEPT: usize = 2;
const GPIB_RELEASE: usize = 1;
const GPIB_READY: usize = 1;
const GPIB_CYCLES: usize = 4000;

/// Models a listener that asserts NRFD as soon as it latches a byte, and answers DAV after the
/// delays above.
struct Listener {
    dav: bool,
    /// Holds pins_in as it stands before the scheduled changes are applied.
    pins: u8,
    /// Lists the changes as `(cycle, mask, level)`: from `cycle` on, the masked pins take `level`.
    scheduled: Vec<(usize, u8, bool)>,
}

impl Listener {
    const fn new() -> Self {
        Self {
            dav: false,
            pins: GPIB_NDAC,
            scheduled: Vec::new(),
        }
    }

    /// Reacts to pins_out of `cycle` by scheduling the answer, then returns pins_in for the next
    /// cycle.
    fn respond(&mut self, cycle: usize, pins_out: u8) -> u8 {
        let dav = pins_out & GPIB_DAV != 0;
        if dav && !self.dav {
            self.pins |= GPIB_NRFD;
            self.scheduled.push((cycle + GPIB_ACCEPT, GPIB_NDAC, false));
        } else if !dav && self.dav {
            self.scheduled.push((cycle + GPIB_RELEASE, GPIB_NDAC, true));
            self.scheduled.push((cycle + GPIB_READY, GPIB_NRFD, false));
        }
        self.dav = dav;
        self.pins_at(cycle + 1)
    }

    /// Applies every change due by `cycle` and returns the resulting pins_in.
    fn pins_at(&mut self, cycle: usize) -> u8 {
        let pins = &mut self.pins;
        self.scheduled.retain(|&(at, mask, level)| {
            let due = at <= cycle;
            if due {
                if level {
                    *pins |= mask;
                } else {
                    *pins &= !mask;
                }
            }
            !due
        });
        *pins
    }
}

/// Holds the SPI lines of proto_spi.rs: SCK on pin 1, CS# on pin 2 and MISO on pin 7.
const SPI_SCK: u8 = 0x02;
const SPI_CS_N: u8 = 0x04;
const SPI_MISO: u8 = 0x80;
const SPI_FRAME_BITS: usize = 8;
const SPI_REPLIES: [u8; 4] = [0x96, 0x5B, 0xE1, 0x3C];
const SPI_RESET_CYCLES: usize = 6;
const SPI_CYCLES: usize = 1000;

/// Models the SPI slave. It sets the next MISO bit on each falling edge of SCK, and the first bit
/// when CS# falls.
struct Slave {
    frame: usize,
    bit: usize,
    prev: u8,
    miso: u8,
}

impl Slave {
    const fn new() -> Self {
        Self {
            frame: 0,
            bit: 0,
            prev: SPI_CS_N,
            miso: 0,
        }
    }

    /// Returns the MISO level for the current bit of the reply, most significant bit first.
    const fn reply_bit(&self) -> u8 {
        let byte = SPI_REPLIES[self.frame % SPI_REPLIES.len()];
        if (byte >> (7 - self.bit)) & 1 == 1 {
            SPI_MISO
        } else {
            0
        }
    }

    /// Returns pins_in for the next cycle, given the pins_out of the cycle that just ran.
    const fn respond(&mut self, pins_out: u8) -> u8 {
        let selected = pins_out & SPI_CS_N == 0;
        let was_selected = self.prev & SPI_CS_N == 0;
        let sck_fell = self.prev & SPI_SCK != 0 && pins_out & SPI_SCK == 0;
        if selected && !was_selected {
            self.bit = 0;
            self.miso = self.reply_bit();
        } else if selected && sck_fell {
            self.bit += 1;
            if self.bit < SPI_FRAME_BITS {
                self.miso = self.reply_bit();
            }
        } else if !selected && was_selected {
            self.frame += 1;
        }
        self.prev = pins_out;
        self.miso
    }
}

/// Holds the I2C address byte for a write to 0x50, and the busy NACKs before the device accepts.
const I2C_WRITE_ADDRESS: u8 = 0x50 << 1;
const I2C_BUSY_NACKS: u32 = 1;
const I2C_CYCLES: usize = 3000;

/// Tracks where the EEPROM is within a byte, as in proto_i2c.rs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum I2cPhase {
    Idle,
    Receiving,
    AckLow,
    AckHigh,
}

/// Models an EEPROM that decodes START, STOP, bytes and ACK from the bus lines it sees.
struct Eeprom {
    phase: I2cPhase,
    count: u8,
    shift: u8,
    addressed: bool,
    selected: bool,
    busy_nacks: u32,
    ack: bool,
    pull_low: bool,
    prev: Lines,
}

impl Eeprom {
    const fn new() -> Self {
        Self {
            phase: I2cPhase::Idle,
            count: 0,
            shift: 0,
            addressed: false,
            selected: false,
            busy_nacks: I2C_BUSY_NACKS,
            ack: false,
            pull_low: false,
            prev: Lines::RESET,
        }
    }

    /// Reacts to the master's pins_out for one cycle and returns the pins_in that it reads next.
    fn respond(&mut self, pins_out: u8) -> u8 {
        let prev = self.prev;
        let now = Lines::from_pins(pins_out, self.pull_low);
        let sda = now.sda;

        match prev.condition_to(now) {
            Some(Condition::Start) => {
                self.phase = I2cPhase::Receiving;
                self.count = 0;
                self.shift = 0;
                self.addressed = true;
                self.selected = false;
            }
            Some(Condition::Stop) => {
                self.phase = I2cPhase::Idle;
                self.pull_low = false;
            }
            None => {}
        }

        if !prev.scl && now.scl {
            if self.phase == I2cPhase::Receiving {
                self.shift = self.shift << 1 | u8::from(sda);
                self.count += 1;
                if self.count == 8 {
                    self.finish_byte();
                }
            }
        } else if prev.scl && !now.scl {
            match self.phase {
                I2cPhase::AckLow => {
                    self.pull_low = self.ack;
                    self.phase = I2cPhase::AckHigh;
                }
                I2cPhase::AckHigh => {
                    self.pull_low = false;
                    self.phase = I2cPhase::Receiving;
                    self.count = 0;
                    self.shift = 0;
                }
                I2cPhase::Idle | I2cPhase::Receiving => {}
            }
        }

        self.prev = now;
        now.to_pins()
    }

    /// Decides the ACK for the byte just received.
    const fn finish_byte(&mut self) {
        let acked = if self.addressed {
            self.addressed = false;
            if self.shift != I2C_WRITE_ADDRESS {
                false
            } else if self.busy_nacks > 0 {
                self.busy_nacks -= 1;
                false
            } else {
                self.selected = true;
                true
            }
        } else {
            self.selected
        };
        self.ack = acked;
        self.phase = I2cPhase::AckLow;
    }
}

/// Holds the I3C header of a private write to dynamic address 0x2A, and the busy NACKs.
const I3C_WRITE_HEADER: u8 = 0x2A << 1;
const I3C_BUSY_NACKS: u32 = 1;
const I3C_CYCLES: usize = 3000;

/// Tracks where the target is within a byte, as in proto_i3c.rs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum I3cPhase {
    Idle,
    Bits { count: u8, shift: u8, header: bool },
    Ninth { value: u8, header: bool },
    Released,
}

/// Models a target that ACKs one header, NACKs busy headers, and releases SDA after each ninth bit.
struct Target {
    phase: I3cPhase,
    busy_nacks: u32,
    pull_low: bool,
    prev: Lines,
}

impl Target {
    const fn new() -> Self {
        Self {
            phase: I3cPhase::Idle,
            busy_nacks: I3C_BUSY_NACKS,
            pull_low: false,
            prev: Lines::RESET,
        }
    }

    /// Reacts to the master's pins_out for one cycle and returns the pins_in that it reads next.
    fn respond(&mut self, pins_out: u8) -> u8 {
        let prev = self.prev;
        let now = Lines::from_pins(pins_out, self.pull_low);
        let sda = now.sda;

        match prev.condition_to(now) {
            Some(Condition::Start) => {
                self.phase = I3cPhase::Bits {
                    count: 0,
                    shift: 0,
                    header: true,
                };
            }
            Some(Condition::Stop) => {
                self.phase = I3cPhase::Idle;
                self.pull_low = false;
            }
            None => {}
        }

        let rising = !prev.scl && now.scl;
        let falling = prev.scl && !now.scl;
        if rising {
            self.phase = match self.phase {
                I3cPhase::Bits {
                    count,
                    shift,
                    header,
                } => {
                    let shift = shift << 1 | u8::from(sda);
                    if count == 7 {
                        I3cPhase::Ninth {
                            value: shift,
                            header,
                        }
                    } else {
                        I3cPhase::Bits {
                            count: count + 1,
                            shift,
                            header,
                        }
                    }
                }
                I3cPhase::Ninth { .. } => I3cPhase::Released,
                other => other,
            };
        } else if falling {
            match self.phase {
                I3cPhase::Ninth {
                    value,
                    header: true,
                } => self.pull_low = self.acknowledges(value),
                I3cPhase::Released => {
                    self.pull_low = false;
                    self.phase = I3cPhase::Bits {
                        count: 0,
                        shift: 0,
                        header: false,
                    };
                }
                _ => {}
            }
        }

        self.prev = now;
        now.to_pins()
    }

    /// Returns whether the target ACKs a header with `value`. A busy target NACKs the first
    /// matching header.
    const fn acknowledges(&mut self, value: u8) -> bool {
        if value != I3C_WRITE_HEADER {
            false
        } else if self.busy_nacks > 0 {
            self.busy_nacks -= 1;
            false
        } else {
            true
        }
    }
}

/// Runs the example `name` on both machines with the stimulus of its proto test, for the same
/// number of cycles.
fn compare_example(name: &str) -> Comparison {
    let words = program(name);
    match name {
        "camera_link" => compare(&words, CAMERA_LINK_CYCLES, |_, _| 0),
        "usb_ls" => compare(&words, USB_LS_CYCLES, |_, _| 0),
        "usb_fs_token" | "usb_fs_in" | "usb_fs_sof" | "usb_fs_data0_ff" | "usb_fs_data1_ff"
        | "usb_fs_ack" | "usb_fs_nak" | "usb_fs_stall" => compare(&words, USB_FS_CYCLES, |_, _| 0),
        "uart_tx" => compare(&words, UART_TX_CYCLES, |_, _| 0),
        "rs232_echo" => compare(&words, RS232_CYCLES, |n, _| rxd(n + 1)),
        "gpib_talker" => {
            let mut listener = Listener::new();
            compare(&words, GPIB_CYCLES, |cycle, out| {
                listener.respond(cycle, out)
            })
        }
        "spi_master" => {
            let mut slave = Slave::new();
            compare(&words, SPI_CYCLES, |cycle, out| {
                if cycle <= SPI_RESET_CYCLES {
                    0
                } else {
                    slave.respond(out)
                }
            })
        }
        "i2c_write" => {
            let mut eeprom = Eeprom::new();
            compare(&words, I2C_CYCLES, |_, out| eeprom.respond(out))
        }
        "i3c_write" => {
            let mut target = Target::new();
            compare(&words, I3C_CYCLES, |_, out| target.respond(out))
        }
        other => panic!("no stimulus for {other}"),
    }
}

/// Asserts that the brick matches the 8-bit CPU in every cycle, and that the pins move, so a run
/// that stays still cannot pass. The match holds for this stimulus only.
fn assert_matches(name: &str) {
    let run = compare_example(name);
    assert_eq!(run.first_split, None, "{name}: pc or pins_out differ");
    assert_eq!(run.first_pins, None, "{name}: pins_out differs");
    assert!(run.pin_changes > 0, "{name}: pins_out never changes");
}

#[test]
fn camera_link_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("camera_link");
}

#[test]
fn usb_ls_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("usb_ls");
}

#[test]
fn usb_fs_token_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("usb_fs_token");
}

#[test]
fn usb_fs_in_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("usb_fs_in");
}

#[test]
fn usb_fs_sof_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("usb_fs_sof");
}

#[test]
fn usb_fs_data0_one_byte_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("usb_fs_data0_ff");
}

#[test]
fn usb_fs_data1_one_byte_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("usb_fs_data1_ff");
}

#[test]
fn usb_fs_nak_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("usb_fs_nak");
}

#[test]
fn usb_fs_stall_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("usb_fs_stall");
}

#[test]
fn usb_fs_ack_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("usb_fs_ack");
}

#[test]
fn uart_tx_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("uart_tx");
}

#[test]
fn gpib_talker_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("gpib_talker");
}

#[test]
fn rs232_echo_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("rs232_echo");
}

#[test]
fn spi_master_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("spi_master");
}

#[test]
fn i2c_write_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("i2c_write");
}

#[test]
fn i3c_write_matches_the_8_bit_cpu_on_the_brick() {
    assert_matches("i3c_write");
}
