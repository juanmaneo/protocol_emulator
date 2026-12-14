// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use super::MAX_PACKET_LEN;

/// Logic levels at one point in an ordered mode-0 capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireSample {
    /// Chip select; false selects the receiver.
    pub cs: bool,
    /// Serial clock; bytes are sampled on rising edges.
    pub sck: bool,
    /// Serial data, most-significant bit first.
    pub data: bool,
}

/// A CS-delimited wire frame cannot be delivered as a byte packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum WireError {
    /// CS rose with an incomplete final byte.
    #[error("QDF CS rose after {bits} bits of the final byte")]
    PartialByte {
        /// Number of sampled bits, from one to seven.
        bits: u8,
    },
    /// CS transitions require the mode-0 idle clock level.
    #[error("QDF clock must be low at a CS boundary")]
    ClockHighBoundary,
    /// Capture remains bounded even when CS is held low indefinitely.
    #[error("QDF wire frame exceeds 512 bytes")]
    TooLong,
}

/// Bounded CS/SCK/DATA to byte-packet adapter, initially at the idle levels.
/// Call sample for all signal changes (or repeated stable samples). Errors are
/// delivered once at CS release, then the next frame starts cleanly. Byte-level
/// CRC/content validation is deliberately left to Packet or BookReceiver so a
/// semantic level error still uses the receiver's rule-6 recovery policy.
#[derive(Clone, Debug)]
pub struct WireCapture {
    previous: WireSample,
    bytes: Vec<u8>,
    byte: u8,
    bits: u8,
    error: Option<WireError>,
}

impl Default for WireCapture {
    fn default() -> Self {
        Self::new()
    }
}

impl WireCapture {
    /// Constructs an idle capture with CS high and SCK/DATA low.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            previous: WireSample {
                cs: true,
                sck: false,
                data: false,
            },
            bytes: Vec::new(),
            byte: 0,
            bits: 0,
            error: None,
        }
    }

    /// Samples ordered logic levels. A successful CS release returns one frame;
    /// intermediate samples return None. No bytes escape a failed frame.
    /// Electrical timing minima cannot be checked without timestamps.
    ///
    /// # Errors
    /// Returns an incomplete-byte, high-clock-boundary, or oversize error when
    /// CS releases a malformed frame. The error resets capture for the next CS.
    pub fn sample(&mut self, sample: WireSample) -> Result<Option<Vec<u8>>, WireError> {
        let previous = self.previous;
        self.previous = sample;
        if previous.cs && !sample.cs {
            self.bytes.clear();
            self.byte = 0;
            self.bits = 0;
            self.error = if previous.sck || sample.sck {
                Some(WireError::ClockHighBoundary)
            } else {
                None
            };
        }
        if !previous.cs && sample.cs {
            let error = self.error.take().or({
                if self.bits != 0 {
                    Some(WireError::PartialByte { bits: self.bits })
                } else if previous.sck || sample.sck {
                    Some(WireError::ClockHighBoundary)
                } else {
                    None
                }
            });
            self.byte = 0;
            self.bits = 0;
            return match error {
                Some(cause) => {
                    self.bytes.clear();
                    Err(cause)
                }
                None => Ok(Some(std::mem::take(&mut self.bytes))),
            };
        }
        if !sample.cs && !previous.sck && sample.sck && self.error.is_none() {
            self.byte = (self.byte << 1) | u8::from(sample.data);
            self.bits += 1;
            if self.bits == 8 {
                if self.bytes.len() == MAX_PACKET_LEN {
                    self.error = Some(WireError::TooLong);
                } else {
                    self.bytes.push(self.byte);
                }
                self.byte = 0;
                self.bits = 0;
            }
        }
        Ok(None)
    }
}
