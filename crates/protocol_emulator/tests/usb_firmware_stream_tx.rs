// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Live SRAM refills use the production serial eFPGA client, never direct memory mutation.

use anyhow::{Result, ensure};
use protocol_emulator::brick::{Brick, EtpuJob, FabricConfig};
use protocol_emulator::cpu::Access;
use protocol_emulator::usb::firmware::{
    FULL_SPEED_STREAM_TX_ASSEMBLY, FULL_SPEED_STREAM_TX_COMPLETE,
    FULL_SPEED_STREAM_TX_FIRST_ADDRESS, FULL_SPEED_STREAM_TX_MAX_PAYLOAD,
    FULL_SPEED_STREAM_TX_REFILL_ADDRESS, FULL_SPEED_STREAM_TX_SLOTS_PER_CHUNK,
    FULL_SPEED_STREAM_TX_START_PIN, FULL_SPEED_STREAM_TX_STATUS_ADDRESS, FullSpeedTxStream,
    FullSpeedTxStreamError, compile_full_speed_stream_transmitter,
};
use protocol_emulator::usb::{DataPid, HandshakePid, TokenPid, UsbPacket};

struct Transmitter {
    brick: Brick,
    outputs: Vec<(u64, u8)>,
    accesses: Vec<(u64, Access)>,
    trace: Vec<(u64, u8)>,
    writes: usize,
}

impl Transmitter {
    fn new() -> Result<Self> {
        Self::with_job(EtpuJob::default())
    }

    fn with_job(job: EtpuJob) -> Result<Self> {
        let program = compile_full_speed_stream_transmitter()?;
        assert_eq!(
            program.len(),
            52,
            "live-refill firmware must fit 64-word IMEM"
        );
        let mut brick = Brick::with_job(job);
        brick.load(&program)?;
        let mut config = FabricConfig::default();
        config.route_int(0, 1);
        config.route_int(1, 2);
        config.route_int(2, 3);
        config.route_ext(7, 13);
        config.route_ext(0, 4);
        brick.load_config(&config)?;
        assert_eq!(brick.pins_out(), 1, "firmware waits at idle J before start");
        Ok(Self {
            brick,
            outputs: Vec::new(),
            accesses: Vec::new(),
            trace: Vec::new(),
            writes: 0,
        })
    }

    fn step(&mut self) -> Result<()> {
        self.brick.step()?;
        let cycle = self.brick.cycles();
        if let Some(pins) = self.brick.cpu().last_out() {
            self.outputs.push((cycle, pins));
        }
        if let Some(access) = self.brick.cpu().last_access() {
            self.accesses.push((cycle, access));
        }
        self.trace.push((cycle, self.brick.pins_out() & 3));
        Ok(())
    }

    fn write_half(&mut self, address: u8, word: u16) -> Result<()> {
        let command = (1_u32 << 22) | (u32::from(address) << 16) | u32::from(word);
        for bit in (0..23).rev() {
            self.brick
                .set_ext_in(2 | u8::from(command & (1 << bit) != 0));
            self.step()?;
        }
        self.brick.set_ext_in(4);
        self.step()?;
        self.brick.set_ext_in(0);
        for _ in 0..8 {
            self.step()?;
            if self.brick.ext_out() & 0x80 == 0 {
                self.writes += 1;
                assert_eq!(
                    self.brick.sram(address),
                    word,
                    "serial write must reach only the requested physical halfword at cycle {}",
                    self.brick.cycles()
                );
                return Ok(());
            }
        }
        anyhow::bail!("serial SRAM write must finish within the uncontended service budget")
    }

    fn transmit(&mut self, stream: &FullSpeedTxStream) -> Result<()> {
        let chunks = stream.chunks();
        self.write_half(FULL_SPEED_STREAM_TX_FIRST_ADDRESS * 2, chunks[0])?;
        self.write_half(
            FULL_SPEED_STREAM_TX_REFILL_ADDRESS * 2,
            chunks.get(1).copied().unwrap_or(0),
        )?;
        self.outputs.clear();
        self.trace.clear();
        self.brick.set_pins_in(1 << FULL_SPEED_STREAM_TX_START_PIN);
        let mut seen = 0;
        let mut start = None;
        let mut next_chunk = 2;
        for _ in 0..chunks.len() * 64 + 128 {
            self.step()?;
            let status = self.brick.word(FULL_SPEED_STREAM_TX_STATUS_ADDRESS);
            if status == FULL_SPEED_STREAM_TX_COMPLETE {
                return Ok(());
            }
            if status != seen {
                assert_eq!(
                    status,
                    seen + 1,
                    "each refill must have one ordered notification"
                );
                seen = status;
            }
            // The feeder uses visible SYNC and the fixed bit grid, not zero-cost SRAM polling.
            // Status reads above are assertions only; real serial polling would consume clocks.
            if self.brick.pins_out() & 3 == 2 {
                start.get_or_insert(self.brick.cycles());
            }
            if let Some(first) = start
                && (self.brick.cycles() - first) % 64 == 16
                && next_chunk <= chunks.len()
            {
                self.write_half(
                    FULL_SPEED_STREAM_TX_REFILL_ADDRESS * 2,
                    chunks.get(next_chunk).copied().unwrap_or(0),
                )?;
                next_chunk += 1;
            }
        }
        anyhow::bail!("live-refill transmitter must reach completion")
    }
}

fn reference_data(pid: u8, payload: &[u8]) -> Vec<u8> {
    let mut crc = 0xffff_u16;
    for byte in payload {
        for bit in 0..8 {
            let feedback = (crc >> 15) ^ u16::from((byte >> bit) & 1);
            crc <<= 1;
            if feedback != 0 {
                crc ^= 0x8005;
            }
        }
    }
    let trailer = (!crc.reverse_bits()).to_le_bytes();
    let mut slots = vec![2, 1, 2, 1, 2, 1, 2, 2];
    let mut pins = 2;
    let mut ones = 0;
    for byte in [pid].iter().chain(payload).chain(&trailer) {
        for bit in 0..8 {
            if byte & (1 << bit) != 0 {
                ones += 1;
            } else {
                pins ^= 3;
                ones = 0;
            }
            slots.push(pins);
            if ones == 6 {
                pins ^= 3;
                slots.push(pins);
                ones = 0;
            }
        }
    }
    slots.extend([0, 0, 1]);
    slots
}

fn assert_waveform(transmitter: &Transmitter, expected: &[u8]) -> Result<()> {
    let Some(&(start, _)) = transmitter.outputs.first() else {
        anyhow::bail!("a nonempty packet must emit output slots")
    };
    let padded = expected.len().div_ceil(8) * 8;
    assert_eq!(
        transmitter.outputs.len(),
        padded,
        "only whole eight-slot chunks are emitted"
    );
    for (index, &(cycle, pins)) in transmitter.outputs.iter().enumerate() {
        assert_eq!(
            cycle,
            start + u64::try_from(index)? * 8,
            "all slot edges, including live refills, must be eight clocks apart"
        );
        assert_eq!(
            pins & 3,
            expected.get(index).copied().unwrap_or(1),
            "independent wire oracle disagrees at slot {index}"
        );
    }
    for &(cycle, pins) in &transmitter.trace {
        if cycle >= start {
            let index = usize::try_from((cycle - start) / 8)?;
            assert_eq!(
                pins,
                expected.get(index).copied().unwrap_or(1),
                "pins changed between bit edges at cycle {cycle}"
            );
        }
    }
    let streamed_loads = transmitter
        .accesses
        .iter()
        .filter(|(cycle, access)| {
            *cycle >= start
                && matches!(
                    access,
                    Access::Load {
                        addr: FULL_SPEED_STREAM_TX_REFILL_ADDRESS,
                        ..
                    }
                )
        })
        .count();
    assert_eq!(
        streamed_loads,
        padded / 8,
        "every chunk must load its successor during the active packet"
    );
    ensure!(
        transmitter.brick.cycles() >= start + u64::try_from(padded)? * 8,
        "completion must follow the final J bit"
    );
    Ok(())
}

#[test]
fn checked_in_image_matches_the_public_compiler() -> Result<()> {
    let words = include_str!("../../../examples/usb_fs_stream_tx.hex")
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|word| !word.starts_with('#'))
        .map(|word| u16::from_str_radix(word, 16))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    assert_eq!(
        words,
        compile_full_speed_stream_transmitter()?,
        "the shipped 52-word image must match its public compiler"
    );
    Ok(())
}

#[test]
fn live_serial_refill_transmits_maximum_full_speed_data_without_packet_sram() -> Result<()> {
    for length in [0, 1, 8, 16, 64, FULL_SPEED_STREAM_TX_MAX_PAYLOAD] {
        for (pid, wire_pid) in [(DataPid::Data0, 0xc3), (DataPid::Data1, 0x4b)] {
            let payload = vec![0xff; length];
            let stream = FullSpeedTxStream::new(&UsbPacket::data(pid, payload.clone()))?;
            let expected = reference_data(wire_pid, &payload);
            assert_eq!(
                stream.packet_slots(),
                expected.len(),
                "stream must include exactly SYNC through EOP"
            );
            assert!(
                stream.chunks().iter().all(|chunk| *chunk != 0),
                "only the end descriptor may be zero"
            );
            let mut transmitter = Transmitter::new()?;
            transmitter.transmit(&stream)?;
            assert_waveform(&transmitter, &expected)?;
            assert_eq!(
                transmitter.writes,
                stream.chunks().len() + 1,
                "all chunks and the terminator must be written through the real serial SRAM client"
            );
            for address in 3..32 {
                assert_eq!(
                    transmitter.brick.word(address),
                    0,
                    "streaming must not allocate packet-sized target SRAM"
                );
            }
            assert_eq!(
                transmitter.brick.sram(3),
                0,
                "the refill upper half stays zero"
            );
            let complete_outputs = transmitter.outputs.len();
            for _ in 0..80 {
                transmitter.step()?;
            }
            assert_eq!(
                transmitter.outputs.len(),
                complete_outputs,
                "a held start input must not replay the packet"
            );
        }
    }
    Ok(())
}

#[test]
fn stream_accepts_full_speed_control_packets_and_pads_only_after_eop() -> Result<()> {
    let mut packets = vec![UsbPacket::sof(0x456)?];
    for pid in [HandshakePid::Ack, HandshakePid::Nak, HandshakePid::Stall] {
        packets.push(UsbPacket::handshake(pid));
    }
    for pid in [TokenPid::Out, TokenPid::In, TokenPid::Setup] {
        packets.push(UsbPacket::token(pid, 127, 15)?);
    }
    for packet in packets {
        let stream = FullSpeedTxStream::new(&packet)?;
        let expected: Vec<_> = packet
            .full_speed_line_states()
            .into_iter()
            .skip(1)
            .map(|state| match state {
                protocol_emulator::usb::LineState::J => 1,
                protocol_emulator::usb::LineState::K => 2,
                protocol_emulator::usb::LineState::Se0 => 0,
            })
            .collect();
        let mut transmitter = Transmitter::new()?;
        transmitter.transmit(&stream)?;
        assert_waveform(&transmitter, &expected)?;
    }
    Ok(())
}

#[test]
fn missing_refill_replays_stale_slots_instead_of_claiming_a_safe_underrun() -> Result<()> {
    let stream = FullSpeedTxStream::new(&UsbPacket::data(DataPid::Data0, (0..64).collect()))?;
    assert_ne!(
        stream.chunks()[1],
        stream.chunks()[2],
        "the stale chunk must differ from the required refill"
    );
    let mut transmitter = Transmitter::new()?;
    transmitter.write_half(0, stream.chunks()[0])?;
    transmitter.write_half(2, stream.chunks()[1])?;
    transmitter
        .brick
        .set_pins_in(1 << FULL_SPEED_STREAM_TX_START_PIN);
    for _ in 0..210 {
        transmitter.step()?;
    }
    let pins: Vec<_> = transmitter
        .outputs
        .iter()
        .map(|(_, pins)| pins & 3)
        .collect();
    assert_eq!(
        &pins[8..16],
        &pins[16..24],
        "without a timely refill the CPU really replays the old mailbox"
    );
    assert_ne!(
        transmitter.brick.word(FULL_SPEED_STREAM_TX_STATUS_ADDRESS),
        FULL_SPEED_STREAM_TX_COMPLETE,
        "no terminator means no completion or safe abort"
    );
    transmitter.write_half(2, 0)?;
    for _ in 0..160 {
        transmitter.step()?;
    }
    assert_eq!(
        transmitter.brick.word(FULL_SPEED_STREAM_TX_STATUS_ADDRESS),
        FULL_SPEED_STREAM_TX_COMPLETE,
        "a subsequent zero descriptor terminates the stream"
    );
    Ok(())
}

#[test]
fn unscheduled_sram_contention_breaks_the_documented_fixed_service_contract() -> Result<()> {
    let stream = FullSpeedTxStream::new(&UsbPacket::data(DataPid::Data0, vec![0xff; 64]))?;
    let mut observed_stretched_slot = false;
    for phase in 0..8 {
        let mut transmitter = Transmitter::with_job(EtpuJob {
            base: 32,
            stream_addr: 34,
            stream_count: 20,
            result_addr: 58,
        })?;
        transmitter.write_half(0, stream.chunks()[0])?;
        transmitter.write_half(2, stream.chunks()[1])?;
        transmitter
            .brick
            .set_pins_in(1 << FULL_SPEED_STREAM_TX_START_PIN);
        for cycle in 0..160 {
            transmitter
                .brick
                .set_ext_in(if cycle == phase + 4 { 8 } else { 0 });
            transmitter.step()?;
        }
        observed_stretched_slot |= transmitter
            .outputs
            .windows(2)
            .any(|pair| pair[1].0 - pair[0].0 != 8);
    }
    assert!(
        observed_stretched_slot,
        "a real competing eTPU request must demonstrate that this image cannot promise contention-safe USB timing"
    );
    Ok(())
}

#[test]
fn stream_rejects_high_speed_pids_and_oversized_full_speed_data() -> Result<()> {
    for packet in [
        UsbPacket::data(DataPid::Data2, vec![]),
        UsbPacket::data(DataPid::Mdata, vec![]),
        UsbPacket::handshake(HandshakePid::Nyet),
        UsbPacket::token(TokenPid::Ping, 0, 0)?,
    ] {
        assert_eq!(
            FullSpeedTxStream::new(&packet),
            Err(FullSpeedTxStreamError::UnsupportedPacket),
            "HS-only packets must not be disguised as full speed"
        );
    }
    let bytes = FULL_SPEED_STREAM_TX_MAX_PAYLOAD + 1;
    assert_eq!(
        FullSpeedTxStream::new(&UsbPacket::data(DataPid::Data0, vec![0; bytes])),
        Err(FullSpeedTxStreamError::PayloadTooLong {
            bytes,
            capacity: FULL_SPEED_STREAM_TX_MAX_PAYLOAD
        }),
        "a CRC-valid oversized DATA packet is still invalid at FS"
    );
    assert!(
        !FULL_SPEED_STREAM_TX_ASSEMBLY.is_empty(),
        "the public source must accompany the compiled image"
    );
    assert_eq!(
        FULL_SPEED_STREAM_TX_SLOTS_PER_CHUNK, 8,
        "refill cadence is a public timing contract"
    );
    Ok(())
}
