// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Stop-and-wait Arty bridge driver and retained-packet publisher service.
//!
//! This protocol controls the local host adapter; it is NOT a QDF wire extension.
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use super::{CodecError, InstrumentDefinition, Packet, Publisher, PublisherError, Quaternion};
use crate::qdf::crc16_ccitt_false;
use crate::qdf_firmware::{QDF_TX_ACCEPTED, QDF_TX_READY, QdfTxError, QdfTxPacket};

/// Failures retain their causes. Any bridge I/O/protocol/transfer failure poisons
/// the driver: a partial packet may already be on the wire and must NOT be retried.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HostError {
    /// Stream operation failed, including a bounded serial read returning EOF.
    #[error("TT bridge I/O failed: {0}")]
    Io(#[from] std::io::Error),
    /// Response CRC, marker, opcode, sequence, or reserved bits were invalid.
    #[error("invalid/stale TT bridge response")]
    Response,
    /// Bridge rejected the request or timed out awaiting physical DONE.
    #[error("TT bridge returned status {0}")]
    Bridge(u8),
    /// A write's physical SRAM echo did not match.
    #[error("SRAM write echo {actual:04x} differs from {expected:04x}")]
    Echo { expected: u16, actual: u16 },
    /// Firmware status contained a value outside BUSY/READY/ACCEPTED.
    #[error("invalid serializer status {0:08x}")]
    Status(u32),
    /// Absolute monotonic transfer deadline elapsed. Delivery is now uncertain.
    #[error("serializer transfer deadline expired")]
    Deadline,
    /// Initialize exactly once; after a fault reset the board and open a new stream.
    #[error("TT host is uninitialized, already initialized, or faulted")]
    State,
    /// Packet rejected before any pin operation.
    #[error(transparent)]
    Packet(#[from] CodecError),
    /// Invalid serializer envelope, before any transport operation.
    #[error(transparent)]
    Envelope(#[from] QdfTxError),
    /// IMEM requires one through 64 words; the rest are padded with NOP.
    #[error("IMEM image has {0} words, expected 1..=64")]
    ProgramLength(usize),
    /// Publisher rejected monotonic time or book ordering without mutation.
    #[error(transparent)]
    Publisher(#[from] PublisherError),
}

#[derive(Debug, PartialEq, Eq)]
enum State {
    Cold,
    Ready,
    Fault,
}

/// Driver for `fpga/arty_a7_qdf_top.sv`, using a real duplex UART byte stream.
///
/// Production may pass a serial `File` configured as 1,000,000 baud 8N1 raw, no flow control,
/// with bounded reads and exclusive ownership (see `qdf_board`). A read/write must
/// return within a bounded time: deadlines cannot interrupt a blocking OS call.
/// Start on a physically reset adapter with no outstanding/queued response.
#[derive(Debug)]
pub struct TtHost<T> {
    stream: T,
    sequence: u16,
    state: State,
}

impl<T: Read + Write> TtHost<T> {
    /// Takes exclusive ownership of the UART stream. No I/O occurs yet.
    #[must_use]
    pub const fn new(stream: T) -> Self {
        Self {
            stream,
            sequence: 0,
            state: State::Cold,
        }
    }

    /// Loads all 64 IMEM words, enables the host, initializes BOTH status
    /// halfwords, and starts the serializer. Pass `compile_qdf_transmitter()`'s words.
    ///
    /// # Errors
    /// Returns a typed stream/bridge/echo error and permanently faults this driver.
    /// Reinitializing an initialized or faulted driver returns `State` without I/O.
    pub fn initialize(&mut self, words: &[u16]) -> Result<(), HostError> {
        if self.state != State::Cold {
            return Err(HostError::State);
        }
        if words.is_empty() || words.len() > 64 {
            return Err(HostError::ProgramLength(words.len()));
        }
        self.state = State::Fault;
        for address in 0_u16..64 {
            let word = words.get(usize::from(address)).copied().unwrap_or(0xe000);
            self.exchange(1, (u32::from(address) << 16) | u32::from(word))?;
        }
        self.exchange(2, 0)?;
        self.write_halfword(8, 0)?;
        self.write_halfword(9, 0)?;
        self.exchange(4, 0)?;
        self.state = State::Ready;
        Ok(())
    }

    fn exchange(&mut self, opcode: u8, data: u32) -> Result<u16, HostError> {
        let mut frame = [0; 10];
        frame[0] = 0xa5;
        frame[1] = opcode;
        frame[2..4].copy_from_slice(&self.sequence.to_le_bytes());
        frame[4..8].copy_from_slice(&data.to_le_bytes());
        let crc = crc16_ccitt_false(&frame[..8]);
        frame[8..].copy_from_slice(&crc.to_le_bytes());
        self.stream.write_all(&frame)?;
        self.stream.flush()?;
        let mut response = [0; 10];
        self.stream.read_exact(&mut response)?;
        if response[0] != 0x5a
            || response[1..4] != frame[1..4]
            || response[6] != 0
            || crc16_ccitt_false(&response[..8]) != u16::from_le_bytes([response[8], response[9]])
        {
            return Err(HostError::Response);
        }
        if response[7] != 0 {
            return Err(HostError::Bridge(response[7]));
        }
        self.sequence = self.sequence.wrapping_add(1);
        Ok(u16::from_le_bytes([response[4], response[5]]))
    }

    fn write_halfword(&mut self, address: u8, expected: u16) -> Result<(), HostError> {
        let actual = self.exchange(
            3,
            (1 << 22) | (u32::from(address) << 16) | u32::from(expected),
        )?;
        if actual != expected {
            return Err(HostError::Echo { expected, actual });
        }
        Ok(())
    }

    fn wait_status(&mut self, expected: u32, deadline: Instant) -> Result<(), HostError> {
        loop {
            Self::check_deadline(deadline)?;
            let low = self.exchange(3, 8 << 16)?;
            let high = self.exchange(3, 9 << 16)?;
            let status = u32::from(low) | (u32::from(high) << 16);
            if status > QDF_TX_ACCEPTED {
                return Err(HostError::Status(status));
            }
            if status == expected {
                return Ok(());
            }
        }
    }

    fn check_deadline(deadline: Instant) -> Result<(), HostError> {
        if Instant::now() >= deadline {
            Err(HostError::Deadline)
        } else {
            Ok(())
        }
    }

    /// Sends one semantically valid packet, with mailbox ownership and echo checks.
    /// Only success proves the last chunk was consumed, CS released, request lowered,
    /// and firmware returned READY. Holds no hidden packet queue.
    ///
    /// # Errors
    /// Invalid packet/state causes no I/O. Other failures permanently fault the
    /// driver; the caller must retain the original bytes as delivery evidence.
    /// The receiver must discard a truncated frame after a board reset; do not replay.
    pub fn transmit(&mut self, bytes: &[u8], deadline: Instant) -> Result<(), HostError> {
        let packet = QdfTxPacket::new(bytes)?;
        Packet::decode(bytes)?;
        if self.state != State::Ready {
            return Err(HostError::State);
        }
        self.state = State::Fault;
        for chunk in packet.chunks() {
            self.wait_status(QDF_TX_READY, deadline)?;
            for (address, command) in (0_u8..8).zip(chunk.host_write_commands()) {
                Self::check_deadline(deadline)?;
                // The low 16 bits are the exact physical write payload.
                let data_bytes = command.to_le_bytes();
                self.write_halfword(address, u16::from_le_bytes([data_bytes[0], data_bytes[1]]))?;
            }
            self.exchange(5, 1)?;
            self.wait_status(QDF_TX_ACCEPTED, deadline)?;
            self.exchange(5, 0)?;
        }
        self.wait_status(QDF_TX_READY, deadline)?;
        self.state = State::Ready;
        Ok(())
    }
}

/// A successful service call, including measured lateness at its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostDelivery {
    /// Number of QDF bytes whose last chunk completed.
    pub bytes: usize,
    /// Start time beyond the publisher's earliest due time (not a wire SLA).
    pub late_by: Duration,
}

/// One bounded retained packet plus a host-resident multi-instrument publisher.
/// On uncertainty this stops instead of retrying/reordering/advancing sequence.
#[derive(Debug)]
pub struct HostPublisher<T> {
    publisher: Publisher,
    host: TtHost<T>,
    pending: Vec<u8>,
}

impl<T: Read + Write> HostPublisher<T> {
    /// Owns the publisher and initialized driver. `service` checks driver state
    /// before committing a packet. No background thread or I/O is started here.
    #[must_use]
    pub const fn new(publisher: Publisher, host: TtHost<T>) -> Self {
        Self {
            publisher,
            host,
            pending: Vec::new(),
        }
    }

    /// Atomically updates a host-resident ten-level book.
    /// # Errors
    /// Invalid ordering is rejected without changing any book or pending packet.
    pub fn set_book(
        &mut self,
        definition: InstrumentDefinition,
        levels: [Quaternion; 10],
    ) -> Result<(), HostError> {
        self.publisher.set_book(definition, levels)?;
        Ok(())
    }

    /// Earliest time to service; use the same monotonic epoch as the publisher.
    #[must_use]
    pub fn next_deadline(&self) -> Duration {
        self.publisher.next_deadline()
    }

    /// Original immutable bytes retained after any uncertain delivery. Never replay
    /// these automatically, even after resetting/reopening the adapter.
    #[must_use]
    pub fn pending_packet(&self) -> Option<&[u8]> {
        if self.pending.is_empty() {
            None
        } else {
            Some(&self.pending)
        }
    }

    /// Polls autonomously, retaining the returned packet BEFORE any transport I/O.
    /// A late call emits current traffic, not historical timer ticks. After failure
    /// no further packets can be generated with this service instance.
    /// # Errors
    /// Publisher errors are transactional. Transport failures retain `pending_packet`
    /// and poison the driver; a new session requires explicit operator recovery.
    pub fn service(
        &mut self,
        now: Duration,
        utc_ns: u64,
        deadline: Instant,
    ) -> Result<Option<HostDelivery>, HostError> {
        if self.host.state != State::Ready {
            return Err(HostError::State);
        }
        let late_by = now.saturating_sub(self.publisher.next_deadline());
        let Some(packet) = self.publisher.poll(now, utc_ns)? else {
            return Ok(None);
        };
        self.pending = packet.encode();
        self.host.transmit(&self.pending, deadline)?;
        let delivery = HostDelivery {
            bytes: self.pending.len(),
            late_by,
        };
        self.pending.clear();
        Ok(Some(delivery))
    }
}
