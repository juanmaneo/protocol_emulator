// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use super::{BookLevel, Header, InstrumentDefinition, Message, Packet, Quaternion};

/// Maximum idle interval on one channel before a heartbeat is due.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);
/// Maximum interval between emitted instrument definitions starting refreshes.
pub const REFRESH_INTERVAL: Duration = Duration::from_secs(5);

/// A rejected publisher operation. No state changes when an operation fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PublisherError {
    /// Poll time went backwards relative to the previous poll or construction.
    #[error("publisher monotonic time moved backwards from {previous:?} to {now:?}")]
    ClockWentBackwards {
        /// Last accepted monotonic time.
        previous: Duration,
        /// Rejected monotonic time.
        now: Duration,
    },
    /// Non-empty bid prices must strictly decrease with depth.
    #[error("bid price does not decrease at level {level}")]
    BidOrder {
        /// Offending position, in 1..=9.
        level: u8,
    },
    /// Non-empty ask prices must strictly increase with depth.
    #[error("ask price does not increase at level {level}")]
    AskOrder {
        /// Offending position, in 1..=9.
        level: u8,
    },
}

#[derive(Debug)]
struct Instrument {
    definition: InstrumentDefinition,
    levels: [Quaternion; 10],
    refreshed: Option<Duration>,
    dirty: bool,
}

/// Host-resident, single-channel QDF publisher with autonomous deadline decisions.
///
/// Feed `poll` elapsed time from a monotonic clock (normally `Instant::elapsed`),
/// independently of UTC `SendTime`. Poll at `next_deadline` and drain all immediately
/// available packets in order through the transport. No caller-generated heartbeat
/// or refresh messages are needed. Multiple channels use independent publishers.
///
/// Books and the pending refresh snapshot live in HOST memory, not Brick SRAM.
/// A book replacement is atomic and emits I, C, then every non-empty L (or a zero
/// L0 for an empty book). Events may span packets; messages never do. Replacement
/// during a drain queues another complete event after the captured old event.
///
/// Returning a packet commits its sequence and traffic time. Retain it until sent:
/// do not poll ahead into an unbounded transport queue, discard, or reorder packets.
/// Transport stalls and late polling can miss deadlines; there is no timing guarantee
/// for an unserviced publisher. A late poll emits one current refresh, not a burst
/// of historical refreshes/heartbeats. This object does not spawn a timer thread.
#[derive(Debug)]
pub struct Publisher {
    channel: u8,
    next_sequence: u32,
    now: Duration,
    last_traffic: Duration,
    instruments: BTreeMap<u16, Instrument>,
    pending: VecDeque<Message>,
}

impl Publisher {
    /// Starts a channel at `first_sequence`, with monotonic epoch `now`.
    /// The first idle heartbeat is due one second later. Books are initially empty.
    #[must_use]
    pub const fn new(channel: u8, first_sequence: u32, now: Duration) -> Self {
        Self {
            channel,
            next_sequence: first_sequence,
            now,
            last_traffic: now,
            instruments: BTreeMap::new(),
            pending: VecDeque::new(),
        }
    }

    /// Atomically inserts/replaces all ten host-resident levels and their definition.
    /// Identical replacements do not create traffic. Changed/new books are due on
    /// the next poll, without postponing other instruments' periodic refreshes.
    /// Empty positions are represented by `Quaternion::default()`.
    ///
    /// # Errors
    /// Rejects nondecreasing non-empty bids or nonincreasing non-empty asks, even
    /// across empty positions. No definition, pending event, or deadline is changed.
    pub fn set_book(
        &mut self,
        definition: InstrumentDefinition,
        levels: [Quaternion; 10],
    ) -> Result<(), PublisherError> {
        let mut previous_bid = None;
        let mut previous_ask = None;
        for (level, quaternion) in (0_u8..10).zip(levels) {
            if let Some((price, _)) = quaternion.bid() {
                if previous_bid.is_some_and(|previous| price >= previous) {
                    return Err(PublisherError::BidOrder { level });
                }
                previous_bid = Some(price);
            }
            if let Some((price, _)) = quaternion.ask() {
                if previous_ask.is_some_and(|previous| price <= previous) {
                    return Err(PublisherError::AskOrder { level });
                }
                previous_ask = Some(price);
            }
        }
        let id = definition.instrument_id();
        match self.instruments.get_mut(&id) {
            Some(book) => {
                if book.definition != definition || book.levels != levels {
                    book.definition = definition;
                    book.levels = levels;
                    book.dirty = true;
                }
            }
            None => {
                self.instruments.insert(
                    id,
                    Instrument {
                        definition,
                        levels,
                        refreshed: None,
                        dirty: true,
                    },
                );
            }
        }
        Ok(())
    }

    /// Earliest monotonic time at which `poll` can produce traffic. Pending or dirty
    /// books return the last poll time, meaning poll again without sleeping.
    /// At the representable Duration limit, deadlines saturate rather than panic.
    #[must_use]
    pub fn next_deadline(&self) -> Duration {
        if !self.pending.is_empty() || self.instruments.values().any(|book| book.dirty) {
            return self.now;
        }
        self.instruments
            .values()
            .filter_map(|book| book.refreshed)
            .map(|refreshed| refreshed.saturating_add(REFRESH_INTERVAL))
            .fold(
                self.last_traffic.saturating_add(HEARTBEAT_INTERVAL),
                Duration::min,
            )
    }

    /// Produces at most one <=512-byte packet, giving refresh/update traffic priority
    /// over heartbeats. Repeat at the same `now` until None to drain a refresh batch.
    /// `send_time` is UTC nanoseconds since midnight; it never controls deadlines and
    /// can roll back or wrap at midnight. Level offsets are zero (snapshot time).
    /// A refresh is timed from returning its I, not from queueing it or returning
    /// its final L. A pending event must finish before a new refresh can be emitted.
    ///
    /// # Errors
    /// Returns `ClockWentBackwards` without mutation if `now` precedes the last poll.
    pub fn poll(
        &mut self,
        now: Duration,
        send_time: u64,
    ) -> Result<Option<Packet>, PublisherError> {
        if now < self.now {
            return Err(PublisherError::ClockWentBackwards {
                previous: self.now,
                now,
            });
        }
        self.now = now;
        if self.pending.is_empty() {
            for book in self.instruments.values_mut() {
                let due = book
                    .refreshed
                    .is_none_or(|time| now - time >= REFRESH_INTERVAL);
                if !book.dirty && !due {
                    continue;
                }
                book.dirty = false;
                let id = book.definition.instrument_id();
                self.pending
                    .push_back(Message::Instrument(book.definition.clone()));
                self.pending.push_back(Message::Clear(id));
                let last = book
                    .levels
                    .iter()
                    .rposition(|q| *q != Quaternion::default());
                for (level, quaternion) in (0_u8..10).zip(book.levels) {
                    if quaternion != Quaternion::default() || (last.is_none() && level == 0) {
                        self.pending.push_back(Message::Level(BookLevel {
                            instrument_id: id,
                            time_offset: 0,
                            last: last.is_none_or(|position| usize::from(level) == position),
                            level,
                            quaternion,
                        }));
                    }
                }
            }
        }
        if self.pending.is_empty() && now - self.last_traffic < HEARTBEAT_INTERVAL {
            return Ok(None);
        }
        let packet = Packet::take_messages(
            Header {
                channel: self.channel,
                seq_num: self.next_sequence,
                send_time,
            },
            &mut self.pending,
        );
        for message in packet.messages() {
            if let Message::Instrument(definition) = message {
                // Only set_book creates instruments and nothing removes them while
                // their captured events are pending, so this lookup always exists.
                self.instruments
                    .get_mut(&definition.instrument_id())
                    .into_iter()
                    .for_each(|book| book.refreshed = Some(now));
            }
        }
        self.next_sequence = self.next_sequence.wrapping_add(1);
        self.last_traffic = now;
        Ok(Some(packet))
    }
}
