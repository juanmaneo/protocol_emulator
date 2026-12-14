// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::codec::{ReceivedMessage, parse_packet};
use super::{CodecError, Header, InstrumentDefinition, LevelError, Message, Quaternion};

/// Identity of a book; identical instrument IDs on different channels are distinct.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BookKey {
    /// Feed channel.
    pub channel: u8,
    /// Channel-local instrument ID.
    pub instrument_id: u16,
}

/// Whether a consumer can use a book's last published snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BookStatus {
    /// A new definition has not completed its first event.
    AwaitingEvent,
    /// The last completed snapshot is usable; another event may be pending.
    Live,
    /// A gap or semantic error requires C followed by a complete fresh event.
    Stale,
    /// C was received after staleness; fresh L messages have not completed yet.
    Recovering,
}

/// An immutable complete event, retaining metadata from its last-marked level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookSnapshot {
    /// Definition in force for this event.
    pub definition: InstrumentDefinition,
    /// Ten positional levels; the all-zero quaternion denotes an empty level.
    pub levels: [Quaternion; 10],
    /// Header of the packet which completed the event.
    pub header: Header,
    /// Offset on the last-marked L, relative to header.send_time.
    pub time_offset: u32,
}

impl BookSnapshot {
    /// Returns event time in nanoseconds without overflowing a wire u64 SendTime.
    #[must_use]
    pub fn event_time_ns(&self) -> u128 {
        u128::from(self.header.send_time) + u128::from(self.time_offset)
    }
}

/// Book metadata and the last completed event. Pending levels are never exposed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Book {
    definition: InstrumentDefinition,
    status: BookStatus,
    snapshot: Option<BookSnapshot>,
    pending: [Quaternion; 10],
}

impl Book {
    /// Returns the latest accepted instrument definition.
    #[must_use]
    pub const fn definition(&self) -> &InstrumentDefinition {
        &self.definition
    }
    /// Returns validity/recovery status for the last snapshot.
    #[must_use]
    pub const fn status(&self) -> BookStatus {
        self.status
    }
    /// Returns the last completed event, even when stale. Consumers must check
    /// status before using it as current market data.
    #[must_use]
    pub const fn snapshot(&self) -> Option<&BookSnapshot> {
        self.snapshot.as_ref()
    }

    fn mark_stale(&mut self) {
        self.status = BookStatus::Stale;
        self.pending = [Quaternion::default(); 10];
    }
}

/// One completed event, returned only after the entire packet was validated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookEvent {
    /// Book which completed an event.
    pub key: BookKey,
    /// Complete event data, independent of subsequent receiver mutations.
    pub snapshot: BookSnapshot,
}

/// A deviation from wrapping +1 on a previously observed channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SequenceGap {
    /// Affected channel.
    pub channel: u8,
    /// Expected sequence, including wrap to zero.
    pub expected: u32,
    /// Actual accepted sequence.
    pub received: u32,
}

/// A semantic failure isolated to one already-defined instrument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelRejection {
    /// Affected book.
    pub key: BookKey,
    /// Invalid level content.
    pub reason: LevelError,
}

/// Atomic outcome of an accepted packet. Lists are in message order except gap
/// invalidations, which precede message processing and are sorted by book key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReceiveReport {
    /// Completed events, including multiple events for one book in one packet.
    pub events: Vec<BookEvent>,
    /// Books invalidated during this packet, once each, even if later recovered.
    pub stale_books: Vec<BookKey>,
    /// Invalid level messages for defined instruments.
    pub rejected_levels: Vec<LevelRejection>,
    /// The channel gap, if any.
    pub sequence_gap: Option<SequenceGap>,
}

impl ReceiveReport {
    fn stale(&mut self, key: BookKey) {
        if !self.stale_books.contains(&key) {
            self.stale_books.push(key);
        }
    }
}

/// Stateful QDF/1 receiver. Validation precedes all mutation and event
/// publication. Sequence tracking, definitions, and books are channel-scoped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookReceiver {
    sequences: BTreeMap<u8, u32>,
    books: BTreeMap<BookKey, Book>,
}

impl BookReceiver {
    /// Constructs an empty receiver; the first accepted packet establishes each
    /// channel's sequence baseline without declaring a gap.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns one book without exposing its pending event.
    #[must_use]
    pub fn book(&self, key: BookKey) -> Option<&Book> {
        self.books.get(&key)
    }

    /// Returns the last structurally accepted sequence for a channel.
    #[must_use]
    pub fn last_sequence(&self, channel: u8) -> Option<u32> {
        self.sequences.get(&channel).copied()
    }

    /// Validates a whole packet, then applies its messages in transmission order.
    /// Unknown instruments/types are ignored. Bad L contents stale only their
    /// defined book, without rejecting valid sibling messages or sequence state.
    ///
    /// # Errors
    /// Returns [`CodecError`] for packet length, CRC, framing, known-message size,
    /// or invalid instrument definitions. On error, absolutely no state changes.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<ReceiveReport, CodecError> {
        let parsed = parse_packet(bytes)?;
        let header = parsed.header;
        let mut report = ReceiveReport::default();
        if let Some(previous) = self.sequences.get(&header.channel) {
            let expected = previous.wrapping_add(1);
            if header.seq_num != expected {
                report.sequence_gap = Some(SequenceGap {
                    channel: header.channel,
                    expected,
                    received: header.seq_num,
                });
                for (key, book) in &mut self.books {
                    if key.channel == header.channel {
                        book.mark_stale();
                        report.stale(*key);
                    }
                }
            }
        }
        self.sequences.insert(header.channel, header.seq_num);
        for received in parsed.messages {
            match received {
                ReceivedMessage::InvalidLevel(instrument_id, reason) => {
                    let key = BookKey {
                        channel: header.channel,
                        instrument_id,
                    };
                    if let Some(book) = self.books.get_mut(&key) {
                        book.mark_stale();
                        report.stale(key);
                        report.rejected_levels.push(LevelRejection { key, reason });
                    }
                }
                ReceivedMessage::Valid(message) => self.apply(header, message, &mut report),
            }
        }
        Ok(report)
    }

    fn apply(&mut self, header: Header, message: Message, report: &mut ReceiveReport) {
        match message {
            Message::Instrument(definition) => {
                let key = BookKey {
                    channel: header.channel,
                    instrument_id: definition.instrument_id(),
                };
                match self.books.get_mut(&key) {
                    Some(book) if book.definition != definition => {
                        book.definition = definition;
                        book.mark_stale();
                        report.stale(key);
                    }
                    Some(_) => {}
                    None => {
                        self.books.insert(
                            key,
                            Book {
                                definition,
                                status: BookStatus::AwaitingEvent,
                                snapshot: None,
                                pending: [Quaternion::default(); 10],
                            },
                        );
                    }
                }
            }
            Message::Clear(instrument_id) => {
                let key = BookKey {
                    channel: header.channel,
                    instrument_id,
                };
                if let Some(book) = self.books.get_mut(&key) {
                    book.pending = [Quaternion::default(); 10];
                    if matches!(book.status, BookStatus::Stale | BookStatus::Recovering) {
                        book.status = BookStatus::Recovering;
                    }
                }
            }
            Message::Level(level) => {
                let key = BookKey {
                    channel: header.channel,
                    instrument_id: level.instrument_id(),
                };
                if let Some(book) = self.books.get_mut(&key) {
                    if book.status == BookStatus::Stale {
                        return;
                    }
                    book.pending[usize::from(level.level())] = level.quaternion();
                    if level.last() {
                        let snapshot = BookSnapshot {
                            definition: book.definition.clone(),
                            levels: book.pending,
                            header,
                            time_offset: level.time_offset(),
                        };
                        book.snapshot = Some(snapshot.clone());
                        book.status = BookStatus::Live;
                        report.events.push(BookEvent { key, snapshot });
                    }
                }
            }
            Message::Unknown(_) => {}
        }
    }
}
