// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Gen1 header-buffer protocol, USB 3.2 Rev 1.1 §§7.2.4.1.1–.12.
//!
//! Operations represent completed packet/command boundaries in U0, not queued writes.
//! The caller serializes returned commands before subsequent packets, pairs DPH/DPP,
//! and owns timers (§7.2.4.1.13), SKPs, power policy and physical Recovery. These types
//! neither truncate packets nor perform an LTSSM transition. Recovery retains RX buffers
//! and unacknowledged TX headers; a fresh instance represents Polling/Hot Reset instead.

use super::link_commands::{Gen1HeaderCredit, Gen1HeaderSequenceNumber, Gen1LinkCommand};
use super::packet::{HeaderPacket, PacketError};
use std::collections::VecDeque;

/// A reason to hand control to the external Recovery LTSSM.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HeaderLinkError {
    /// No U0 operations are permitted until external Recovery completes.
    #[error("link requires physical Recovery")]
    RecoveryRequired,
    /// The peer's acknowledgement is inconsistent with outstanding packets.
    #[error("unexpected acknowledgement sequence {0}")]
    Acknowledgement(u8),
    /// Credits must follow sequence advertisement, then advance A, B, C, D, A.
    #[error("out of order header credit")]
    CreditOrder,
    /// More credits than the four receive buffers were advertised.
    #[error("remote credit count exceeds four")]
    CreditOverflow,
    /// No new header can be sent without peer advertisement and credit.
    #[error("header transmission is blocked")]
    Blocked,
    /// This command belongs to another link function.
    #[error("command is not a transmitter flow-control command")]
    Command,
    /// A header arrived out of sequence or without a receive buffer.
    #[error("unexpected receive sequence or receive buffer exhaustion")]
    ReceiveOrder,
    /// Three consecutive header validation attempts failed.
    #[error("three consecutive corrupt header attempts")]
    RepeatedCorruption,
    /// Packet alignment or syntax was lost; the original cause is retained.
    #[error("invalid header framing: {0}")]
    Packet(#[from] PacketError),
}

struct ReplayBlocked;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Replay {
    None,
    Lbad(usize),
    Recovery(usize),
}

/// Four retained headers and the actual remote LCRD/sequence state for one transmitter.
#[derive(Debug)]
pub struct HeaderTransmitter {
    pending: VecDeque<HeaderPacket>,
    next: u8,
    credits: u8,
    credit_index: u8,
    advertised: bool,
    recovery: bool,
    replay: Replay,
}

impl HeaderTransmitter {
    /// Starts a fresh Polling/Hot Reset epoch, awaiting LGOOD_7 and LCRD_A.
    #[must_use]
    pub fn new() -> Self {
        Self {
            pending: VecDeque::with_capacity(4),
            next: 0,
            credits: 0,
            credit_index: 0,
            advertised: false,
            recovery: false,
            replay: Replay::None,
        }
    }

    /// Applies a received LGOOD/LCRD/LBAD after its wire CRC has been checked.
    /// Returns LRTY on LBAD, even with no outstanding headers; transmit it before replay.
    ///
    /// # Errors
    /// Protocol violations latch Recovery; unsupported commands and blocked state do not
    /// alter counters. LGOOD retires a TX buffer but never creates receive credit.
    pub fn command(
        &mut self,
        command: Gen1LinkCommand,
    ) -> Result<Option<Gen1LinkCommand>, HeaderLinkError> {
        self.ensure_u0()?;
        let result = match command {
            Gen1LinkCommand::Lgood(sequence) => self.acknowledge(sequence.get()),
            Gen1LinkCommand::Lcrd(credit) => self.credit(credit),
            Gen1LinkCommand::Lbad => {
                self.replay = Replay::Lbad(0);
                return Ok(Some(Gen1LinkCommand::Lrty));
            }
            _ => return Err(HeaderLinkError::Command),
        };
        if result.is_err() {
            self.recovery = true;
        }
        result.map(|()| None)
    }

    /// Emits a new header, assigning the next modulo-eight sequence number.
    ///
    /// # Errors
    /// Returns `RecoveryRequired` or `Blocked`; failed calls do not consume credit or sequence.
    pub fn transmit(&mut self, packet: HeaderPacket) -> Result<HeaderPacket, HeaderLinkError> {
        self.ensure_u0()?;
        self.reserve_new(packet).ok_or(HeaderLinkError::Blocked)
    }

    fn reserve_new(&mut self, packet: HeaderPacket) -> Option<HeaderPacket> {
        if !self.advertised
            || self.credits == 0
            || self.pending.len() == 4
            || self.replay != Replay::None
        {
            return None;
        }
        let emitted = packet.sequenced(self.next, packet.control().delayed());
        self.next = (self.next + 1) & 7;
        self.credits -= 1;
        self.pending.push_back(emitted);
        Some(emitted)
    }

    /// Emits one retained header, setting DL and recomputing only the link-control CRC5.
    /// LBAD replay consumes no additional credit; Recovery replay consumes fresh credit.
    /// Call until `None` before sending new headers. Host/peripheral policy sets DL here;
    /// a hub must also discard the associated DPP, which is not stored by this header API.
    ///
    /// # Errors
    /// Returns `RecoveryRequired` or `Blocked` while awaiting advertisement/fresh credit.
    pub fn replay_next(&mut self) -> Result<Option<HeaderPacket>, HeaderLinkError> {
        self.ensure_u0()?;
        self.reserve_replay()
            .map_err(|ReplayBlocked| HeaderLinkError::Blocked)
    }

    // The integrated port owns the U0 guard; backpressure here is not a link error.
    pub(super) fn schedule(
        &mut self,
        packet: Option<HeaderPacket>,
    ) -> Option<(HeaderPacket, bool)> {
        match self.reserve_replay() {
            Err(ReplayBlocked) => None,
            Ok(Some(header)) => Some((header, true)),
            Ok(None) => packet
                .and_then(|value| self.reserve_new(value))
                .map(|header| (header, false)),
        }
    }

    fn reserve_replay(&mut self) -> Result<Option<HeaderPacket>, ReplayBlocked> {
        let (index, needs_credit) = match self.replay {
            Replay::None => return Ok(None),
            Replay::Lbad(index) => (index, false),
            Replay::Recovery(index) => (index, true),
        };
        let Some(packet) = self.pending.get(index).copied() else {
            self.replay = Replay::None;
            return Ok(None);
        };
        if !self.advertised || (needs_credit && self.credits == 0) {
            return Err(ReplayBlocked);
        }
        if needs_credit {
            self.credits -= 1;
        }
        self.replay = if needs_credit {
            Replay::Recovery(index + 1)
        } else {
            Replay::Lbad(index + 1)
        };
        Ok(Some(packet.sequenced(packet.control().sequence(), true)))
    }

    /// Freezes transmission when the external LTSSM or a timer requires Recovery.
    pub const fn require_recovery(&mut self) {
        self.recovery = true;
    }

    /// Re-enters U0 after physical Recovery, retaining sequences and outstanding headers.
    /// Fresh peer advertisement determines which retained headers need replay, without LRTY.
    pub const fn resume_u0(&mut self) {
        self.recovery = false;
        self.advertised = false;
        self.credits = 0;
        self.credit_index = 0;
        self.replay = Replay::Recovery(0);
    }

    /// Returns unacknowledged header count, independent of remote credit count.
    #[must_use]
    pub fn outstanding(&self) -> usize {
        self.pending.len()
    }

    pub(super) fn oldest_sequence(&self) -> Option<u8> {
        self.pending
            .front()
            .map(|packet| packet.control().sequence())
    }

    pub(super) fn retains(&self, sequence: u8) -> bool {
        self.pending
            .iter()
            .any(|packet| packet.control().sequence() == sequence)
    }

    /// Returns the remote receive buffers available for new or Recovery transmissions.
    #[must_use]
    pub const fn credits(&self) -> u8 {
        self.credits
    }

    const fn ensure_u0(&self) -> Result<(), HeaderLinkError> {
        if self.recovery {
            Err(HeaderLinkError::RecoveryRequired)
        } else {
            Ok(())
        }
    }

    fn acknowledge(&mut self, sequence: u8) -> Result<(), HeaderLinkError> {
        if !self.advertised {
            let first = self
                .pending
                .front()
                .map_or(self.next, |packet| packet.control().sequence());
            let retired = usize::from((sequence.wrapping_add(1).wrapping_sub(first)) & 7);
            if retired > self.pending.len() {
                return Err(HeaderLinkError::Acknowledgement(sequence));
            }
            self.pending.drain(..retired);
            self.advertised = true;
            if self.pending.is_empty() {
                self.replay = Replay::None;
            }
            return Ok(());
        }
        if self
            .pending
            .front()
            .map(|packet| packet.control().sequence())
            != Some(sequence)
        {
            return Err(HeaderLinkError::Acknowledgement(sequence));
        }
        self.pending.pop_front();
        self.replay = match self.replay {
            Replay::Lbad(index) => Replay::Lbad(index.saturating_sub(1)),
            Replay::Recovery(index) => Replay::Recovery(index.saturating_sub(1)),
            Replay::None => Replay::None,
        };
        Ok(())
    }

    fn credit(&mut self, credit: Gen1HeaderCredit) -> Result<(), HeaderLinkError> {
        if !self.advertised || credit != credit_at(self.credit_index) {
            return Err(HeaderLinkError::CreditOrder);
        }
        if self.credits == 4 {
            return Err(HeaderLinkError::CreditOverflow);
        }
        self.credits += 1;
        self.credit_index = (self.credit_index + 1) & 3;
        Ok(())
    }
}

impl Default for HeaderTransmitter {
    fn default() -> Self {
        Self::new()
    }
}

/// Receive outcome. Accepted headers remain buffered until `dequeue` returns their credit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HeaderReception {
    /// Emit this LGOOD for the newly accepted header.
    Accepted(Gen1LinkCommand),
    /// Emit LBAD once, then discard headers until LRTY or Recovery.
    Retry(Gen1LinkCommand),
    /// A header was ignored while waiting for LRTY.
    Ignored,
}

pub(super) enum ValidatedReception {
    Accepted(HeaderPacket, Gen1LinkCommand),
    Retry(Gen1LinkCommand),
    Ignored,
}

/// Four receive buffers, expected sequence and consecutive-attempt error tracking.
#[derive(Debug, Default)]
pub struct HeaderReceiver {
    pending: VecDeque<HeaderPacket>,
    next: u8,
    credit_index: u8,
    failures: u8,
    waiting_retry: bool,
    recovery: bool,
}

impl HeaderReceiver {
    /// Starts a fresh receiver; call `enter_u0` when the physical link enters U0.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the ordered sequence/credit advertisement on U0 entry, including Recovery.
    /// Buffered headers and the expected sequence survive Recovery. Call once per U0 entry.
    #[must_use]
    pub fn enter_u0(&mut self) -> Vec<Gen1LinkCommand> {
        self.waiting_retry = false;
        self.failures = 0;
        self.recovery = false;
        let mut commands = vec![ack((self.next.wrapping_sub(1)) & 7)];
        self.credit_index = 0;
        for _ in self.pending.len()..4 {
            commands.push(Gen1LinkCommand::Lcrd(credit_at(self.credit_index)));
            self.credit_index = (self.credit_index + 1) & 3;
        }
        commands
    }

    /// Consumes one complete aligned header. Corrupt CRCs elicit at most two LBADs.
    ///
    /// # Errors
    /// Sequence/buffer/framing violations and the third corrupt attempt latch Recovery.
    pub fn receive(
        &mut self,
        symbols: &[super::Symbol],
    ) -> Result<HeaderReception, HeaderLinkError> {
        self.receive_validated(symbols)
            .map(|reception| match reception {
                ValidatedReception::Accepted(_, command) => HeaderReception::Accepted(command),
                ValidatedReception::Retry(command) => HeaderReception::Retry(command),
                ValidatedReception::Ignored => HeaderReception::Ignored,
            })
    }

    pub(super) fn receive_validated(
        &mut self,
        symbols: &[super::Symbol],
    ) -> Result<ValidatedReception, HeaderLinkError> {
        if self.recovery {
            return Err(HeaderLinkError::RecoveryRequired);
        }
        if self.waiting_retry {
            return Ok(ValidatedReception::Ignored);
        }
        match HeaderPacket::decode(symbols) {
            Ok(packet) => {
                if packet.control().sequence() != self.next || self.pending.len() == 4 {
                    self.recovery = true;
                    return Err(HeaderLinkError::ReceiveOrder);
                }
                self.pending.push_back(packet);
                let command = ack(self.next);
                self.next = (self.next + 1) & 7;
                self.failures = 0;
                Ok(ValidatedReception::Accepted(packet, command))
            }
            Err(PacketError::HeaderCrc | PacketError::Link(_)) => {
                self.failures += 1;
                if self.failures == 3 {
                    self.recovery = true;
                    return Err(HeaderLinkError::RepeatedCorruption);
                }
                self.waiting_retry = true;
                Ok(ValidatedReception::Retry(Gen1LinkCommand::Lbad))
            }
            Err(error) => {
                self.recovery = true;
                Err(HeaderLinkError::Packet(error))
            }
        }
    }

    /// Applies a checked LRTY; it does not reset the consecutive failed-attempt count.
    pub const fn retry(&mut self) {
        self.waiting_retry = false;
    }

    /// Suspends reception when the external link controller enters Recovery.
    /// Buffered headers may still be processed, but no stale LCRD is generated.
    pub const fn require_recovery(&mut self) {
        self.recovery = true;
    }

    /// Releases one processed header. In U0 returns one cyclic LCRD, even after LBAD.
    /// During Recovery the inner command is `None`: the freed buffer is instead counted
    /// by `enter_u0`, so it cannot be advertised twice. The outer `None` means no packet.
    #[must_use]
    pub fn dequeue(&mut self) -> Option<(HeaderPacket, Option<Gen1LinkCommand>)> {
        let packet = self.pending.pop_front()?;
        if self.recovery {
            return Some((packet, None));
        }
        let command = Gen1LinkCommand::Lcrd(credit_at(self.credit_index));
        self.credit_index = (self.credit_index + 1) & 3;
        Some((packet, Some(command)))
    }
}

const fn ack(sequence: u8) -> Gen1LinkCommand {
    // Sequence is already reduced modulo eight; use the existing wire constructor.
    Gen1LinkCommand::Lgood(Gen1HeaderSequenceNumber::from_link_counter(sequence))
}

const fn credit_at(index: u8) -> Gen1HeaderCredit {
    match index {
        0 => Gen1HeaderCredit::A,
        1 => Gen1HeaderCredit::B,
        2 => Gen1HeaderCredit::C,
        _ => Gen1HeaderCredit::D,
    }
}
