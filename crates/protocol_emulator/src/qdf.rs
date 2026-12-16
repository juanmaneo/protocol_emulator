// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! QDF/1 host publisher, packet codec, transactional receiver, and mode-0 wire capture.
//!
//! This is a host-side model of `docs/quaternion_depth_feed_spec.md`, independent
//! of instruction-set firmware. [`Packet::decode`] is strict; [`BookReceiver`]
//! separates structural validation from invalid level content so rule 6 cannot
//! accidentally discard valid sibling messages. No state changes on framing or
//! CRC failure, including sequence tracking.
//!
//! Draft-spec interpretations:
//! - Instrument IDs are scoped to a channel. The first accepted sequence is a
//!   baseline; all later deviations from wrapping +1 (including duplicates and
//!   reordering) mark that channel's books stale, then process the received packet.
//! - A new definition permits the initial `I` + `L` example without a `C`.
//!   Identical definitions preserve state; changed definitions stale the book
//!   and require a new `C` + fresh `L` + last marker.
//! - `C` starts an event but does not publish it. Working levels can span packets;
//!   only the last-marked `L` publishes an immutable, complete snapshot. Staleness
//!   preserves the last snapshot, explicitly labelled unusable by book status.
//! - I/C sizes and L messages too short to name an instrument are structural.
//!   Once an L names an instrument, missing fields, bad varints, levels, reserved
//!   flags, and inconsistent empty sides are book-local errors, including short
//!   or overlong quaternion fields. Invalid definitions reject the packet, since
//!   no recovery rule is specified.
//! - Non-minimal varints are accepted within the five-byte/u32 bounds; encoding
//!   is canonical. Price sums and event times are widened rather than wrapped.
//! - ASCII symbols are space-padded without imposing an unstated character set
//!   beyond ASCII. Cross-level price ordering is a publisher obligation, not a
//!   reason for dropping a structurally sound packet.
//! - Wire capture checks edge/byte framing, not analog timing or nanosecond
//!   minima; callers provide ordered pin samples, including the idle state.
//!
//! # Architecture fit
//!
//! The existing Cpu/Brick cycle models expose pin edges and shared SRAM stalls,
//! so WireCapture is a suitable independent oracle for a bit-banging transmitter.
//! A complete 512-byte packet cannot fit the brick's 64 x 16-bit SRAM (128 bytes),
//! nor can even one uncompressed ten-level book (160 bytes before metadata).
//! Keep packet construction and book state on the host; firmware needs bounded
//! chunks and a feeder, not an assumed in-SRAM packet or order-book database.
//! This module does not model firmware timing, analog signals, or hardware RX.

mod codec;
mod host;
mod publisher;
mod receiver;
mod wire;

pub use codec::{
    BookLevel, CodecError, Header, InstrumentDefinition, LevelError, MAX_PACKET_LEN,
    MIN_PACKET_LEN, Message, Packet, Quaternion, UnknownMessage, crc16_ccitt_false,
};
pub use host::{HostDelivery, HostError, HostPublisher, TtHost};
pub use publisher::{HEARTBEAT_INTERVAL, Publisher, PublisherError, REFRESH_INTERVAL};
pub use receiver::{
    Book, BookEvent, BookKey, BookReceiver, BookSnapshot, BookStatus, LevelRejection,
    ReceiveReport, SequenceGap,
};
pub use wire::{WireCapture, WireError, WireSample};
