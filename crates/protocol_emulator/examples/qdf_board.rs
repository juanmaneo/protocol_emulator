// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Linux serial backend for the dedicated Arty QDF-to-external-TT host image.
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use protocol_emulator::qdf::{HostPublisher, InstrumentDefinition, Publisher, Quaternion, TtHost};
use protocol_emulator::qdf_firmware::compile_qdf_transmitter;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        bail!(
            "usage: qdf_board /dev/serial/by-id/DEVICE RUN_SECONDS (reset adapter first; take an exclusive flock externally)"
        );
    }
    let seconds: u64 = args[2].parse().context("RUN_SECONDS must be an integer")?;
    let port = &args[1];
    let configured = Command::new("stty")
        .args([
            "-F", port, "1000000", "raw", "-echo", "-ixon", "-ixoff", "-crtscts", "cs8", "-cstopb",
            "-parenb", "min", "0", "time", "5",
        ])
        .status()
        .context("configure Linux serial port with stty")?;
    if !configured.success() {
        bail!("stty failed with {configured}");
    }
    let mut stream = OpenOptions::new()
        .read(true)
        .write(true)
        .open(port)
        .context("open serial port")?;
    let mut discard = [0; 256];
    let drain_start = Instant::now();
    while stream
        .read(&mut discard)
        .context("drain stale serial bytes before boot")?
        != 0
    {
        if drain_start.elapsed() > Duration::from_secs(2) {
            bail!("serial input is not idle; reset adapter and retry explicitly");
        }
    }
    let mut host = TtHost::new(stream);
    host.initialize(&compile_qdf_transmitter()?)
        .context("initialize external TT serializer")?;
    let epoch = Instant::now();
    let mut service = HostPublisher::new(Publisher::new(1, u32::MAX, Duration::ZERO), host);
    for id in 1..=2 {
        let mut levels = [Quaternion::default(); 10];
        for (index, level) in levels.iter_mut().enumerate() {
            let depth = u32::try_from(index)?;
            *level = Quaternion::new(
                u32::MAX - 20 - depth,
                u32::MAX,
                u32::MAX - 20 + 2 * depth,
                u32::MAX,
            )?;
        }
        service.set_book(InstrumentDefinition::new(id, "QDFHOST", -2, 1)?, levels)?;
    }
    while epoch.elapsed() < Duration::from_secs(seconds) {
        std::thread::sleep(service.next_deadline().saturating_sub(epoch.elapsed()));
        let utc_ns = u64::try_from(
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() % 86_400_000_000_000,
        )?;
        match service.service(
            epoch.elapsed(),
            utc_ns,
            Instant::now() + Duration::from_secs(2),
        ) {
            Ok(Some(delivery)) => eprintln!(
                "sent {} bytes; service-start lateness {:?}",
                delivery.bytes, delivery.late_by
            ),
            Ok(None) => (),
            Err(error) => {
                if let Some(bytes) = service.pending_packet() {
                    std::fs::create_dir_all("target/qdf-board")?;
                    let path = format!(
                        "target/qdf-board/uncertain-{}.bin",
                        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
                    );
                    let mut evidence = File::options().write(true).create_new(true).open(&path)?;
                    std::io::Write::write_all(&mut evidence, bytes)?;
                    eprintln!(
                        "retained uncertain packet at {path}; reset adapter and resynchronize receiver; DO NOT replay"
                    );
                }
                return Err(error).context("stopped after uncertain delivery; no retry");
            }
        }
    }
    Ok(())
}
