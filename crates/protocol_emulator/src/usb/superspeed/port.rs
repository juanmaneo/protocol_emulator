// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Integrated Gen1 U0 packet scheduler. USB 3.2 Rev 1.1 §§7.2.2.3, 7.2.4.1,
//! Table 7-7. Packet-boundary PHY callbacks preserve the 10us/5ms timers without
//! truncating DPPs. The external PHY owns symbol lock, elastic buffering, SKP/Idle
//! scheduling, LFPS, receiver detection and physical Recovery. Pass scheduled Idle/SKP
//! through this port so all groups share continuing coding state. Downstream
//! power/presence policy is integrated; endpoint responses remain in `endpoint`.
use super::framing::{Gen1Framing, Gen1FramingError};
use super::header_link::{HeaderLinkError, HeaderReceiver, HeaderTransmitter, ValidatedReception};
use super::idle::Gen1IdleScrambling;
use super::link_commands::{Gen1LinkCommand, Gen1LinkError};
use super::packet::HeaderPacket;
use super::polling::{Gen1HostPolling, Gen1HostPollingError, Gen1HostPollingState};
use super::power::{
    EntryPolicy, Gen1PowerPolicy, LowPowerState, PowerError, PowerEvent, PowerState,
};
use super::transfer::{Gen1Transfer, TransferError};
use super::{
    CodeWord10, CodecError, ControlSymbol, Decoder, Encoder, Gen1Context, Gen1Scrambler, Symbol,
};
use std::{collections::VecDeque, time::Duration};

/// Operational boundary; Draining forbids new sends but lets the active packet finish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortState {
    /// New packets may be scheduled, subject to credit and retry rules.
    U0,
    /// A link error occurred; the PHY must finish the in-flight transfer.
    Draining,
    /// Only retained receive buffers may be drained until physical reacquisition.
    Recovery,
    /// Low-power, exit-handshake or administrative state; inspect the PHY work boundary.
    Power(PowerState),
}

/// A complete receive result. Failed DPPs still consumed/acknowledged a valid header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReceivedTransfer {
    /// Header and its immediately associated payload are valid.
    Packet(Gen1Transfer),
    /// Higher layers must discard payload and perform their protocol-specific recovery.
    Rejected {
        /// The independently validated and acknowledged DPH.
        header: HeaderPacket,
        /// Payload integrity or association failure.
        error: TransferError,
    },
}

/// PHY work kind, used to report the actual end of a header before the end of its DPP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransmissionKind {
    /// Eight-symbol link command, with no header-completion callback.
    Command,
    /// Header followed by its complete DPP, if present.
    Packet,
    /// Bounded logical Idle/SKP work, which does not restart the 10us presence timer.
    Idle,
}

/// One atomic scheduled transfer; submit all code groups contiguously to the PHY.
#[derive(Debug)]
pub struct Transmission {
    /// Report `header_transmitted` after the first 20 groups for a Packet.
    pub kind: TransmissionKind,
    /// Already scrambled/8b10b-encoded groups, maintaining continuing TX coding state.
    pub codewords: Vec<CodeWord10>,
}

/// A typed integration failure; invalid time/callback calls do not mutate state.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PortError {
    /// The operation requires a different link state.
    #[error("port is not in U0")]
    NotU0,
    /// Timestamp precedes the last accepted link event.
    #[error("time moved backwards")]
    Time,
    /// No bounded packet or command queue slot is available.
    #[error("bounded port queue is full")]
    QueueFull,
    /// The current PHY transfer has not completed.
    #[error("PHY already owns a transmission")]
    Busy,
    /// Callback has no corresponding in-flight boundary.
    #[error("no matching PHY transmission callback")]
    Callback,
    /// Complete packet notification arrived before its header notification.
    #[error("packet's header completion has not been reported")]
    HeaderNotReported,
    /// Input exceeds the bounded packet size or cannot hold framing.
    #[error("invalid aligned receive length {0}")]
    Length(usize),
    /// The Polling model could not transfer its negotiated coding state.
    #[error("polling handoff: {0}")]
    Polling(#[from] Gen1HostPollingError),
    /// Continuing 8b/10b state is no longer reliable.
    #[error("receive coding failed: {0}")]
    Coding(#[from] CodecError),
    /// The aligned input does not start with recognizable framing.
    #[error("receive framing failed: {0}")]
    Framing(#[from] Gen1FramingError),
    /// Recognized framing does not begin a complete header or command.
    #[error("unexpected receive framing")]
    UnexpectedFraming,
    /// Link command failed duplication, CRC or syntax validation.
    #[error("link command failed: {0}")]
    Command(#[from] Gen1LinkError),
    /// Sequence, credit or header validation requires link recovery.
    #[error("header link failed: {0}")]
    Header(#[from] HeaderLinkError),
    /// Link queues/credits/advertisements are not yet quiescent for local entry.
    #[error("link is not ready for low-power entry")]
    PowerNotReady,
    /// LGO arrived before the peer completed sequence and credit advertisement.
    #[error("power request arrived before link initialization completed")]
    Initialization,
    /// An Idle/SKP batch must contain one through 1024 decoded symbols.
    #[error("invalid Idle/SKP batch length {0}")]
    IdleLength(usize),
    /// Unframed Idle batches allow only logical zero data and complete SKP pairs.
    #[error("invalid Idle/SKP symbol {symbol:?} at offset {offset}")]
    IdleSymbol {
        /// Decoded symbol offset, including the first symbol of an incomplete SKP pair.
        offset: usize,
        /// The unexpected symbol.
        symbol: Symbol,
    },
    /// Power-policy callback or timestamp failed.
    #[error("power policy: {0}")]
    Power(#[from] PowerError),
}

#[derive(Clone, Copy, Debug)]
enum Flight {
    Command(Gen1LinkCommand),
    Packet {
        sequence: u8,
        header_reported: bool,
        retry_timer_candidate: bool,
    },
    Idle,
}

#[derive(Clone, Copy, Debug)]
enum PendingTimer {
    Stopped,
    Running(Duration),
    RetrySuspended,
}

/// Owns both header directions, bounded packet queues and negotiated coding state.
/// API timestamps are actual connector-completion timestamps, in monotonic order.
/// The PHY must report the header boundary before peer acknowledgements can be delivered.
#[derive(Debug)]
pub struct Gen1Port {
    tx: HeaderTransmitter,
    rx: HeaderReceiver,
    decoder: Decoder,
    descrambler: Gen1Scrambler,
    encoder: Encoder,
    scrambler: Gen1Scrambler,
    context: Gen1Context,
    pending: VecDeque<Gen1Transfer>,
    received: VecDeque<ReceivedTransfer>,
    commands: VecDeque<Gen1LinkCommand>,
    flight: Option<Flight>,
    state: PortState,
    now: Duration,
    pending_timer: PendingTimer,
    // Sequence bits identify connector-completed headers, not scheduler reservations.
    completed_headers: u8,
    credit_since: Option<Duration>,
    advertised: bool,
    power: Gen1PowerPolicy,
    entry_policy: EntryPolicy,
    after_drain: PortState,
    idle_since: Option<Duration>,
    last_command: Duration,
    pending_timeouts: u8,
    peer_initialized: bool,
}

impl Gen1Port {
    /// Takes the existing Polling model only after its U0 handshake completed. TX
    /// coding must be the PHY's continuing state after its own last Idle symbol.
    ///
    /// # Errors
    /// Rejects an incomplete/failed Polling handoff or nonmonotonic time.
    pub fn from_polling(
        mut polling: Gen1HostPolling,
        encoder: Encoder,
        scrambler: Gen1Scrambler,
        now: Duration,
    ) -> Result<Self, PortError> {
        polling.advance_time(now)?;
        let state = polling.state();
        let (decoder, descrambler, policy) = polling.into_coding_state()?;
        if state != Gen1HostPollingState::U0 {
            return Err(PortError::NotU0);
        }
        let mut rx = HeaderReceiver::new();
        let commands = rx.enter_u0().into();
        Ok(Self {
            tx: HeaderTransmitter::new(),
            rx,
            decoder,
            descrambler,
            encoder,
            scrambler,
            context: context(policy),
            pending: VecDeque::new(),
            received: VecDeque::new(),
            commands,
            flight: None,
            state: PortState::U0,
            now,
            pending_timer: PendingTimer::Running(now),
            completed_headers: 0,
            credit_since: Some(now),
            advertised: false,
            power: Gen1PowerPolicy::new(now),
            entry_policy: EntryPolicy::Reject,
            after_drain: PortState::Recovery,
            idle_since: Some(now),
            last_command: now,
            pending_timeouts: 0,
            peer_initialized: false,
        })
    }

    /// Returns the scheduler/PHY recovery boundary.
    #[must_use]
    pub const fn state(&self) -> PortState {
        self.state
    }

    /// Queues a validated complete transfer. At most four unsent transfers are stored.
    ///
    /// # Errors
    /// Returns `QueueFull`; queued packets survive recoverable link errors.
    pub fn enqueue(&mut self, transfer: Gen1Transfer) -> Result<(), PortError> {
        if self.pending.len() == 4 {
            return Err(PortError::QueueFull);
        }
        self.pending.push_back(transfer);
        Ok(())
    }

    /// Polls the real link deadlines. Expiry while transmitting enters Draining;
    /// expiry between packets enters Recovery immediately. No packet is truncated.
    ///
    /// # Errors
    /// Returns `Time` without changing state for a backwards timestamp.
    pub fn advance_time(&mut self, now: Duration) -> Result<PortState, PortError> {
        if now < self.now {
            return Err(PortError::Time);
        }
        self.now = now;
        self.power.update_time(now);
        self.sync_power();
        if self.state == PortState::U0 && self.power.commands_allowed() {
            let pending_expired = matches!(
                self.pending_timer,
                PendingTimer::Running(start) if now - start >= Duration::from_micros(10)
            );
            if pending_expired {
                self.pending_timeouts += 1;
                if self.pending_timeouts == 4 {
                    self.power.require_inactive();
                    self.sync_power();
                } else {
                    self.recover();
                }
            } else if self
                .credit_since
                .is_some_and(|start| now - start >= Duration::from_millis(5))
                || now - self.last_command >= Duration::from_millis(1)
            {
                self.pending_timeouts = 0;
                self.recover();
            }
        }
        Ok(self.state)
    }

    /// Schedules commands first, then LBAD/Recovery replays, then new packets.
    /// Delayed replay headers omit DPP as allowed by §7.2.4.1.12. First service any
    /// due SKPs through `idle_transmission`: commands cannot precede scheduled SKPs
    /// (§7.2.2.3). Do not insert raw code groups into an already encoded transmission.
    /// A local LGO remains deferred until link readiness is rechecked here; work that
    /// arrived after the request must drain before the request can be issued.
    ///
    /// # Errors
    /// Returns `Busy`, `Time`, `NotU0` or a typed header-link failure. Lack of credits
    /// returns `None`; it never consumes the queued transfer.
    pub fn next_transmission(&mut self, now: Duration) -> Result<Option<Transmission>, PortError> {
        self.advance_time(now)?;
        if self.flight.is_some() {
            return Err(PortError::Busy);
        }
        if self.state != PortState::U0 {
            return Err(PortError::NotU0);
        }
        if let Some(command) = self.power.pending_command() {
            let initiating = matches!(
                command,
                Gen1LinkCommand::LgoU1 | Gen1LinkCommand::LgoU2 | Gen1LinkCommand::LgoU3
            );
            if !initiating || self.link_quiescent() {
                return Ok(Some(
                    self.encode(Flight::Command(command), &command.symbols()),
                ));
            }
        }
        if !self.power.commands_allowed() {
            return Ok(None);
        }
        if let Some(command) = self.commands.pop_front() {
            return Ok(Some(
                self.encode(Flight::Command(command), &command.symbols()),
            ));
        }
        if !self.power.packets_allowed() {
            return Ok(None);
        }
        let candidate = self.pending.front().map(Gen1Transfer::header);
        let Some((header, replay)) = self.tx.schedule(candidate) else {
            if self
                .idle_since
                .is_some_and(|start| now - start >= Duration::from_micros(10))
            {
                let command = Gen1LinkCommand::Ldn;
                return Ok(Some(
                    self.encode(Flight::Command(command), &command.symbols()),
                ));
            }
            return Ok(None);
        };
        // Replay keeps the unsent queue untouched and intentionally omits DPP.
        let transfer = if replay {
            None
        } else {
            self.pending.pop_front()
        };
        let symbols = transfer.map_or_else(
            || header.symbols(),
            |value| value.with_header(header).symbols(),
        );
        Ok(Some(self.encode(
            Flight::Packet {
                sequence: header.control().sequence(),
                header_reported: false,
                retry_timer_candidate: replay
                    && matches!(self.pending_timer, PendingTimer::RetrySuspended),
            },
            &symbols,
        )))
    }

    /// PHY callback at the last header symbol, not at the end of the following DPP.
    ///
    /// # Errors
    /// Returns `Callback` for no packet, a command, or a duplicate report; `Time` for
    /// backwards time. Starts the pending timer on first send/oldest LBAD replay.
    pub fn header_transmitted(&mut self, now: Duration) -> Result<(), PortError> {
        let Some(Flight::Packet {
            sequence,
            header_reported: false,
            retry_timer_candidate,
        }) = self.flight
        else {
            return Err(PortError::Callback);
        };
        self.advance_time(now)?;
        self.flight = Some(Flight::Packet {
            sequence,
            header_reported: true,
            retry_timer_candidate,
        });
        if self.state == PortState::U0 {
            // A late LGOOD may already have retired this replay's original attempt.
            if self.tx.retains(sequence) {
                self.completed_headers |= 1 << sequence;
                match self.pending_timer {
                    PendingTimer::Stopped => self.pending_timer = PendingTimer::Running(now),
                    PendingTimer::RetrySuspended
                        if retry_timer_candidate && self.tx.oldest_sequence() == Some(sequence) =>
                    {
                        self.pending_timer = PendingTimer::Running(now);
                    }
                    _ => {}
                }
            }
            if self.credit_since.is_none() && self.tx.credits() < 4 {
                self.credit_since = Some(now);
            }
        }
        Ok(())
    }

    /// PHY callback after the last symbol of the entire command/header/DPP.
    ///
    /// # Errors
    /// Returns `Callback`, `HeaderNotReported` or `Time`, without prematurely releasing
    /// the active transfer. Returns Recovery after a deadline expired during the packet.
    pub fn transmission_complete(&mut self, now: Duration) -> Result<PortState, PortError> {
        let flight = self.flight.ok_or(PortError::Callback)?;
        if matches!(
            flight,
            Flight::Packet {
                header_reported: false,
                ..
            }
        ) {
            return Err(PortError::HeaderNotReported);
        }
        let logical_idle = matches!(flight, Flight::Idle);
        self.advance_time(now)?;
        self.flight = None;
        if self.state == PortState::Draining {
            self.state = self.after_drain;
        } else if let Flight::Command(completed_command) = flight {
            self.power.transmitted(now, completed_command);
            self.sync_power();
        }
        if !logical_idle {
            self.idle_since =
                (self.state == PortState::U0 && self.power.commands_allowed()).then_some(now);
        }
        Ok(self.state)
    }

    /// Receives one aligned command or contiguous header/DPP from the PHY. Feed all
    /// intervening Idle/SKP groups through `receive_idle`, not a separate decoder.
    /// Coding errors freeze the port until physical reacquisition. Valid headers
    /// always receive their link ACK even when DPP integrity/association fails.
    ///
    /// # Errors
    /// Returns time/state/length/coding/framing/link errors; malformed traffic requests
    /// Recovery, except invalid link commands are reported and discarded (§7.3.5),
    /// and corrupt LPMA reception cannot trigger Recovery before PM_ENTRY timeout.
    /// Presence commands are returned to the caller; power commands are consumed here.
    pub fn receive(
        &mut self,
        now: Duration,
        words: &[CodeWord10],
    ) -> Result<Option<Gen1LinkCommand>, PortError> {
        self.advance_time(now)?;
        if self.state != PortState::U0 {
            return Err(PortError::NotU0);
        }
        if words.len() < 4 || words.len() > 1056 {
            if self.power.commands_allowed() {
                self.pending_timeouts = 0;
                self.recover();
            }
            return Err(PortError::Length(words.len()));
        }
        let result = self.decode_receive(words);
        // A recognizable but invalid link command is discarded, not a Recovery cause (§7.3.5).
        if result.is_err()
            && !matches!(result, Err(PortError::Command(_)))
            && self.power.commands_allowed()
        {
            self.pending_timeouts = 0;
            self.recover();
        }
        self.sync_power();
        result
    }

    /// Encodes unframed logical Idle zeros and caller-scheduled complete SKP pairs
    /// with the same TX coding state as packets. First service due SKPs at a legal
    /// boundary (§6.4.3.1), even if commands are queued; otherwise prefer work from
    /// `next_transmission` over Idle. Complete each batch via `transmission_complete`.
    /// Idle remains permitted during the post-LAU wait in U0. The adapter owns SKP
    /// cadence, legal insertion boundaries, elastic buffering and timely scheduling.
    ///
    /// # Errors
    /// Returns time/state/busy/length/symbol errors. Invalid batches consume no TX coding state.
    pub fn idle_transmission(
        &mut self,
        now: Duration,
        symbols: &[Symbol],
    ) -> Result<Transmission, PortError> {
        self.advance_time(now)?;
        if self.state != PortState::U0 {
            return Err(PortError::NotU0);
        }
        if self.flight.is_some() {
            return Err(PortError::Busy);
        }
        validate_idle(symbols)?;
        Ok(self.encode(Flight::Idle, symbols))
    }

    /// Consumes a PHY-delimited, SKP-inclusive batch of unframed logical Idle.
    /// Never strip Idle/SKP behind this receiver's back: all groups affect continuing
    /// coding state. Each batch must end outside a SKP pair and outside framing.
    /// Idle does not substitute for the downstream port's 1ms link-command supervision.
    ///
    /// # Errors
    /// Returns time/state/length/coding/symbol errors. Corrupt traffic requires Recovery,
    /// except during the mandatory post-LAU wait for LPMA/PM_ENTRY timeout.
    pub fn receive_idle(&mut self, now: Duration, words: &[CodeWord10]) -> Result<(), PortError> {
        self.advance_time(now)?;
        if self.state != PortState::U0 {
            return Err(PortError::NotU0);
        }
        let result = if words.is_empty() || words.len() > 1024 {
            Err(PortError::IdleLength(words.len()))
        } else {
            self.decode_symbols(words)
                .and_then(|symbols| validate_idle(&symbols))
        };
        if result.is_err() && self.power.commands_allowed() {
            self.pending_timeouts = 0;
            self.recover();
        }
        result
    }

    /// Releases the oldest received transfer and queues exactly its LCRD. During Recovery,
    /// buffer availability is instead advertised on the next U0 entry.
    ///
    /// # Errors
    /// Returns `QueueFull` before releasing anything if commands cannot be queued.
    pub fn dequeue(&mut self) -> Result<Option<ReceivedTransfer>, PortError> {
        if self.commands.len() == 16 {
            return Err(PortError::QueueFull);
        }
        if let Some((_, Some(command))) = self.rx.dequeue() {
            self.commands.push_back(command);
        }
        Ok(self.received.pop_front())
    }

    /// PHY callback after physical Recovery completed and RX/TX coding was reacquired.
    /// No new reset epoch is invented: old headers, sequences and received packets survive.
    ///
    /// # Errors
    /// Returns `NotU0` unless at Recovery (not Draining), or `Time` on backwards time.
    pub fn recovery_complete(
        &mut self,
        now: Duration,
        decoder: Decoder,
        descrambler: Gen1Scrambler,
        encoder: Encoder,
        scrambler: Gen1Scrambler,
        policy: Gen1IdleScrambling,
    ) -> Result<(), PortError> {
        if self.state != PortState::Recovery {
            return Err(PortError::NotU0);
        }
        self.advance_time(now)?;
        if self.state != PortState::Recovery {
            return Err(PortError::NotU0);
        }
        // advance_time already checked the exit bound at this exact timestamp.
        self.power.enter_u0();
        self.decoder = decoder;
        self.descrambler = descrambler;
        self.encoder = encoder;
        self.scrambler = scrambler;
        self.context = context(policy);
        self.tx.resume_u0();
        self.commands = self.rx.enter_u0().into();
        self.state = PortState::U0;
        self.advertised = false;
        self.peer_initialized = false;
        self.pending_timer = PendingTimer::Running(now);
        self.credit_since = Some(now);
        self.idle_since = Some(now);
        self.last_command = now;
        Ok(())
    }

    /// Returns downstream power negotiation and the exact pending PHY work boundary.
    #[must_use]
    pub const fn power_state(&self) -> PowerState {
        self.power.state()
    }

    /// Selects higher-layer acceptance of peer U1/U2 requests. This does not initiate entry.
    pub const fn set_entry_policy(&mut self, policy: EntryPolicy) {
        self.entry_policy = policy;
    }

    /// Whether all link packets, acknowledgements, credits and advertisements are complete.
    /// Higher-layer endpoint ACK/PING/LMP requirements must additionally be checked by the caller.
    #[must_use]
    pub fn power_ready(&self) -> bool {
        self.power.state() == PowerState::U0 && self.link_quiescent()
    }

    /// Requests higher-layer-approved entry; command timers start only on actual PHY completion.
    ///
    /// # Errors
    /// Returns `PowerNotReady`, time or policy errors without consuming a queued transfer.
    pub fn request_low_power(
        &mut self,
        now: Duration,
        target: LowPowerState,
    ) -> Result<(), PortError> {
        self.advance_time(now)?;
        if !self.power_ready() {
            return Err(PortError::PowerNotReady);
        }
        self.power.begin_request(target);
        Ok(())
    }

    /// Reports an LFPS/Ping/receiver-detection/higher-layer event. A transition with
    /// an active TX transfer drains that transfer before asking the PHY to change state.
    ///
    /// # Errors
    /// Returns typed time/state/residency/retry-delay errors; no PHY success is inferred.
    pub fn power_event(
        &mut self,
        now: Duration,
        event: PowerEvent,
    ) -> Result<PortState, PortError> {
        self.advance_time(now)?;
        let result = self.power.event(now, event);
        if event == PowerEvent::Recovery {
            self.pending_timeouts = 0;
        }
        self.sync_power();
        result?;
        Ok(self.state)
    }

    /// Whether the low-power PHY owes its periodic U2/U3 receiver-detection operation.
    #[must_use]
    pub fn receiver_detection_due(&self) -> bool {
        self.power.receiver_detection_due()
    }

    /// Interrupted local entry to retry after Recovery if higher-layer conditions still hold.
    #[must_use]
    pub const fn power_retry_request(&self) -> Option<LowPowerState> {
        self.power.retry_request()
    }

    fn link_quiescent(&self) -> bool {
        self.state == PortState::U0
            && self.flight.is_none()
            && self.pending.is_empty()
            && self.received.is_empty()
            && self.commands.is_empty()
            && self.advertised
            && self.tx.outstanding() == 0
            && self.tx.credits() == 4
    }

    fn encode(&mut self, flight: Flight, symbols: &[Symbol]) -> Transmission {
        let kind = match flight {
            Flight::Command(_) => TransmissionKind::Command,
            Flight::Packet { .. } => TransmissionKind::Packet,
            Flight::Idle => TransmissionKind::Idle,
        };
        if kind != TransmissionKind::Idle {
            self.idle_since = None;
        }
        let codewords = symbols
            .iter()
            .map(|symbol| {
                self.encoder
                    .encode(self.scrambler.process(*symbol, self.context))
            })
            .collect();
        self.flight = Some(flight);
        Transmission { kind, codewords }
    }

    fn recover(&mut self) {
        self.power.require_recovery();
        self.freeze(PortState::Recovery);
    }

    fn sync_power(&mut self) {
        let target = match self.power.state() {
            PowerState::U0 | PowerState::Requesting(_) | PowerState::Accepting(_) => return,
            PowerState::Recovery => PortState::Recovery,
            state => PortState::Power(state),
        };
        self.freeze(target);
    }

    fn freeze(&mut self, target: PortState) {
        self.after_drain = target;
        self.state = if self.flight.is_some() {
            PortState::Draining
        } else {
            target
        };
        self.idle_since = None;
        self.pending_timer = PendingTimer::Stopped;
        self.completed_headers = 0;
        self.credit_since = None;
        self.tx.require_recovery();
        self.rx.require_recovery();
        self.commands.clear();
    }

    fn decode_symbols(&mut self, words: &[CodeWord10]) -> Result<Vec<Symbol>, PortError> {
        let mut symbols = Vec::with_capacity(words.len());
        for word in words {
            let symbol = self.decoder.decode(*word)?;
            symbols.push(self.descrambler.process(symbol, self.context));
        }
        Ok(symbols)
    }

    fn decode_receive(
        &mut self,
        words: &[CodeWord10],
    ) -> Result<Option<Gen1LinkCommand>, PortError> {
        let symbols = self.decode_symbols(words)?;
        match Gen1Framing::decode(&symbols[..4])? {
            Gen1Framing::LinkCommandStart => {
                self.receive_command(Gen1LinkCommand::decode(&symbols)?)
            }
            Gen1Framing::HeaderPacketStart if symbols.len() >= 20 => {
                if self.power.state() == PowerState::Requesting(LowPowerState::U3)
                    && self.power.pending_command() != Some(Gen1LinkCommand::LgoU3)
                {
                    return Ok(None);
                }
                match self.rx.receive_validated(&symbols[..20])? {
                    ValidatedReception::Accepted(header, command) => {
                        let delivery = match Gen1Transfer::decode_payload(header, &symbols[20..]) {
                            Ok(transfer) => ReceivedTransfer::Packet(transfer),
                            Err(error) => ReceivedTransfer::Rejected { header, error },
                        };
                        self.received.push_back(delivery);
                        self.queue_command(command)?;
                    }
                    ValidatedReception::Retry(command) => self.queue_command(command)?,
                    ValidatedReception::Ignored => {}
                }
                Ok(None)
            }
            _ => Err(PortError::UnexpectedFraming),
        }
    }

    fn receive_command(
        &mut self,
        command: Gen1LinkCommand,
    ) -> Result<Option<Gen1LinkCommand>, PortError> {
        self.last_command = self.now;
        match command {
            Gen1LinkCommand::LgoU1
            | Gen1LinkCommand::LgoU2
            | Gen1LinkCommand::LgoU3
            | Gen1LinkCommand::Lau
            | Gen1LinkCommand::Lxu
            | Gen1LinkCommand::Lpma => {
                if matches!(
                    command,
                    Gen1LinkCommand::LgoU1 | Gen1LinkCommand::LgoU2 | Gen1LinkCommand::LgoU3
                ) && !self.peer_initialized
                {
                    return Err(PortError::Initialization);
                }
                let quiescent = self.power_ready();
                if let Some(reply) =
                    self.power
                        .received_command(command, self.entry_policy, quiescent)
                {
                    self.queue_command(reply)?;
                }
            }
            Gen1LinkCommand::Lrty => self.rx.retry(),
            Gen1LinkCommand::Lgood(_) | Gen1LinkCommand::Lcrd(_) | Gen1LinkCommand::Lbad => {
                if let Some(reply) = self.tx.command(command)? {
                    self.queue_command(reply)?;
                }
                match command {
                    Gen1LinkCommand::Lgood(sequence) => {
                        self.completed_headers &= !(1 << sequence.get());
                        if self.advertised {
                            self.pending_timeouts = 0;
                        }
                        if self.tx.outstanding() == 0 {
                            self.pending_timer = PendingTimer::Stopped;
                        } else if !matches!(self.pending_timer, PendingTimer::RetrySuspended) {
                            self.pending_timer = if self.advertised && self.completed_headers != 0 {
                                PendingTimer::Running(self.now)
                            } else {
                                PendingTimer::Stopped
                            };
                        }
                        self.advertised = true;
                    }
                    Gen1LinkCommand::Lcrd(_) => {
                        if self.advertised && self.tx.credits() == 4 {
                            self.peer_initialized = true;
                        }
                        self.credit_since = (self.tx.credits() < 4).then_some(self.now)
                    }
                    _ => {
                        self.pending_timer = if self.tx.outstanding() == 0 {
                            PendingTimer::Stopped
                        } else {
                            PendingTimer::RetrySuspended
                        };
                        // Only a replay scheduled after this LBAD may restart its timer.
                        if let Some(Flight::Packet {
                            retry_timer_candidate,
                            ..
                        }) = &mut self.flight
                        {
                            *retry_timer_candidate = false;
                        }
                    }
                }
            }
            _ => return Ok(Some(command)),
        }
        Ok(None)
    }

    fn queue_command(&mut self, command: Gen1LinkCommand) -> Result<(), PortError> {
        if self.commands.len() == 16 {
            return Err(PortError::QueueFull);
        }
        self.commands.push_back(command);
        Ok(())
    }
}

fn validate_idle(symbols: &[Symbol]) -> Result<(), PortError> {
    if symbols.is_empty() || symbols.len() > 1024 {
        return Err(PortError::IdleLength(symbols.len()));
    }
    let mut remaining = symbols.iter().copied().enumerate();
    while let Some((offset, symbol)) = remaining.next() {
        match symbol {
            Symbol::Data(0) => {}
            Symbol::Control(ControlSymbol::K28_1) => {
                if remaining.next().map(|(_, next)| next) != Some(symbol) {
                    return Err(PortError::IdleSymbol { offset, symbol });
                }
            }
            _ => return Err(PortError::IdleSymbol { offset, symbol }),
        }
    }
    Ok(())
}

const fn context(policy: Gen1IdleScrambling) -> Gen1Context {
    match policy {
        Gen1IdleScrambling::Enabled => Gen1Context::Normal,
        Gen1IdleScrambling::Disabled => Gen1Context::Training,
    }
}
