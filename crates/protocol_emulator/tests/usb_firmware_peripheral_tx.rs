// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public packet staging contract and pin-only production TT/PDK integration.

use anyhow::{Context, Result, ensure};
use protocol_emulator::usb::firmware::{
    FullSpeedTxStreamError, InvalidUsbCpuTxStatus, USB_CPU_TX_ASSEMBLY, USB_CPU_TX_DATA_ADDRESSES,
    USB_CPU_TX_OUTCOME_ADDRESS, USB_CPU_TX_REQUEST_PIN, USB_CPU_TX_SEQUENCE_ADDRESS,
    UsbCpuTxOutcome, UsbCpuTxPacket, compile_usb_cpu_transmitter,
};
use protocol_emulator::usb::{DataPid, HandshakePid, LineState, TokenPid, UsbPacket};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

fn packets() -> Result<Vec<UsbPacket>> {
    let mut packets = vec![];
    for pid in [HandshakePid::Ack, HandshakePid::Nak, HandshakePid::Stall] {
        packets.push(UsbPacket::handshake(pid));
    }
    for pid in [TokenPid::Out, TokenPid::In, TokenPid::Setup] {
        packets.push(UsbPacket::token(pid, 127, 15)?);
    }
    packets.push(UsbPacket::sof(0x456)?);
    for pid in [DataPid::Data0, DataPid::Data1] {
        for length in [0, 1, 8, 64, 1023] {
            packets.push(UsbPacket::data(pid, vec![0xff; length]));
            packets.push(UsbPacket::data(
                pid,
                (0..length).map(|index| index.to_le_bytes()[0]).collect(),
            ));
        }
    }
    Ok(packets)
}

fn pins(packet: &UsbPacket) -> Vec<u8> {
    packet.full_speed_line_states()[1..]
        .iter()
        .map(|state| match state {
            LineState::J => 1,
            LineState::K => 2,
            LineState::Se0 => 0,
        })
        .collect()
}

#[test]
fn staged_records_preserve_every_slot_without_eop_padding() -> Result<()> {
    for packet in packets()? {
        let staged = UsbCpuTxPacket::new(&packet)?;
        let mut decoded = vec![];
        ensure!(
            staged.chunks().last() == Some(&[1, 1]),
            "explicit end record"
        );
        for pair in &staged.chunks()[..staged.chunks().len() - 1] {
            for &word in pair {
                let mut rest = word;
                let mut tokens = 0;
                while rest != 1 {
                    ensure!(rest > 1 && tokens < 4, "bounded word sentinel");
                    let mut token = rest & 127;
                    ensure!(token >= 2, "neither START nor END in packet data");
                    let mut count = 0;
                    while token != 1 {
                        decoded.push(if token & 1 == 1 { 1 } else { 2 });
                        count += 1;
                        token >>= 1;
                    }
                    ensure!(count <= 6, "bounded six-slot token");
                    rest >>= 7;
                    tokens += 1;
                }
            }
        }
        decoded.extend([0, 0, 1]);
        ensure!(decoded == pins(&packet), "no altered or padded wire slots");
    }
    Ok(())
}

#[test]
fn firmware_and_typed_status_contract_remain_bounded() -> Result<()> {
    ensure!(
        compile_usb_cpu_transmitter()?.len() == 51,
        "64-word IMEM budget"
    );
    ensure!(
        USB_CPU_TX_ASSEMBLY.contains("wait high, 7"),
        "acknowledged GPIO"
    );
    ensure!(USB_CPU_TX_DATA_ADDRESSES == [0, 1], "two staging words");
    ensure!(USB_CPU_TX_SEQUENCE_ADDRESS == 2, "sequence mailbox");
    ensure!(USB_CPU_TX_OUTCOME_ADDRESS == 3, "outcome mailbox");
    ensure!(USB_CPU_TX_REQUEST_PIN == 6, "independent producer request");
    for (raw, expected) in [
        (2, UsbCpuTxOutcome::Complete),
        (6, UsbCpuTxOutcome::Underflow),
        (10, UsbCpuTxOutcome::Aborted),
        (14, UsbCpuTxOutcome::UnderflowAndAbort),
    ] {
        ensure!(UsbCpuTxOutcome::try_from(raw)? == expected, "typed outcome");
    }
    for raw in [0, 1, 3, 4, 8, 16, 0x82, u32::MAX] {
        ensure!(
            UsbCpuTxOutcome::try_from(raw) == Err(InvalidUsbCpuTxStatus(raw)),
            "reject partial, busy, reserved or acknowledgement bits"
        );
    }
    ensure!(
        InvalidUsbCpuTxStatus(0).to_string().contains("0x00000000"),
        "actionable invalid status"
    );
    for packet in [
        UsbPacket::handshake(HandshakePid::Nyet),
        UsbPacket::data(DataPid::Data2, vec![]),
        UsbPacket::data(DataPid::Mdata, vec![]),
    ] {
        ensure!(
            UsbCpuTxPacket::new(&packet) == Err(FullSpeedTxStreamError::UnsupportedPacket),
            "no fake high-speed capability"
        );
    }
    ensure!(
        UsbCpuTxPacket::new(&UsbPacket::data(DataPid::Data0, vec![0; 1024]))
            == Err(FullSpeedTxStreamError::PayloadTooLong {
                bytes: 1024,
                capacity: 1023
            }),
        "bounded full-speed payload"
    );
    Ok(())
}

#[test]
#[ignore = "requires Icarus/Verilator/Yosys and the real IHP SRAM PDK; run with --ignored"]
fn production_tt_streams_through_serial_sram_and_external_serializer() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let work = root.join("target/usb-cpu-tx");
    fs::create_dir_all(&work)?;
    let mut image = String::new();
    for instruction in compile_usb_cpu_transmitter()? {
        writeln!(image, "{instruction:04x}")?;
    }
    fs::write(work.join("program.hex"), image)?;
    let vectors = packets()?;
    let failed_packet = UsbPacket::data(DataPid::Data0, vec![0xff; 64]);
    let mut stimulus = format!("{}\n", vectors.len() + 5);
    for (mode, packet) in vectors
        .iter()
        .map(|packet| (0, packet))
        .chain((1..=5).map(|mode| (mode, &failed_packet)))
    {
        let staged = UsbCpuTxPacket::new(packet)?;
        let samples = pins(packet);
        writeln!(
            stimulus,
            "{mode} {} {}",
            staged.chunks().len(),
            samples.len()
        )?;
        for pair in staged.chunks() {
            writeln!(stimulus, "{:08x} {:08x}", pair[0], pair[1])?;
        }
        for sample in samples {
            writeln!(stimulus, "{sample}")?;
        }
    }
    fs::write(work.join("vectors.txt"), stimulus)?;
    let run = Command::new("sh")
        .current_dir(&root)
        .arg("scripts/check_usb_cpu_tx.sh")
        .output()
        .context("run production TT and standalone serializer regression")?;
    let stdout = String::from_utf8(run.stdout)?;
    let stderr = String::from_utf8(run.stderr)?;
    println!("{stdout}{stderr}");
    ensure!(
        run.status.success(),
        "production pin regression failed: {stdout}{stderr}"
    );
    ensure!(
        stdout.lines().any(|line| line == "PASS"),
        "explicit RTL verdict"
    );
    Ok(())
}
