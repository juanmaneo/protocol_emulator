// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! USB 3.2 Gen 2 data-block encoding and the shared 23-bit scrambler primitive.
//!
//! This module handles data blocks only. Control-block layouts, ordered-set policies, SKP handling,
//! lane distribution and link training belong to the higher link layer and are not implemented here.

/// USB 3.2 Gen 2 lane 0 LFSR seed.
pub const USB3_GEN2_SEED: u32 = 0x1d_bfbc;
/// USB4 Gen 2/3 training and resynchronization LFSR seed.
pub const USB4_GEN2_GEN3_SEED: u32 = 0x1f_eedd;
/// USB4 Gen 2/3 lane 1 LFSR seed used after CL0s exit.
pub const USB4_GEN2_GEN3_LANE1_SEED: u32 = 0x06_07bb;
const LFSR_MASK: u32 = 0x7f_ffff;
const LFSR_POLYNOMIAL: u32 = 0x21_0124;

/// Reports an invalid 23-bit LFSR seed or block header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Gen2Error {
    /// The seed must be nonzero and fit the 23-bit LFSR.
    #[error("23-bit scrambler seed 0x{0:08X} is invalid")]
    InvalidSeed(u32),
    /// A data block must carry the `0011` header.
    #[error("128b/132b data block has header 0b{0:04b}, expected 0b0011")]
    InvalidDataHeader(u8),
}

/// Maintains one USB3/USB4 23-bit additive scrambler state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scrambler23 {
    state: u32,
}

impl Scrambler23 {
    /// Creates a scrambler from a nonzero 23-bit seed.
    ///
    /// # Errors
    /// Returns [`Gen2Error::InvalidSeed`] if `seed` is zero or exceeds 23 bits.
    pub const fn new(seed: u32) -> Result<Self, Gen2Error> {
        if seed == 0 || seed > LFSR_MASK {
            Err(Gen2Error::InvalidSeed(seed))
        } else {
            Ok(Self { state: seed })
        }
    }

    /// Creates the USB 3.2 Gen 2 lane 0 scrambler.
    pub const fn usb3_gen2() -> Self {
        Self {
            state: USB3_GEN2_SEED,
        }
    }

    /// Returns the current 23-bit LFSR state.
    pub const fn state(&self) -> u32 {
        self.state
    }

    /// Scrambles or descrambles one bit and advances the LFSR once.
    pub fn process_bit(&mut self, bit: bool) -> bool {
        let output = self.state & (1 << 22) != 0;
        self.state = advance(self.state);
        bit ^ output
    }

    /// Scrambles or descrambles one byte, processing its least significant bit first.
    pub fn process_byte_lsb_first(&mut self, byte: u8) -> u8 {
        (0..8).fold(0, |output, index| {
            let input = byte & (1_u8 << index) != 0;
            output | (u8::from(self.process_bit(input)) << index)
        })
    }

    /// Encodes one 128-bit data payload into a 132-bit USB 3.2 Gen 2 data block.
    ///
    /// The four-bit data header is `0011` transmitted least-significant bit first. The scrambler
    /// does not advance for the header and processes all 128 payload bits least-significant bit first.
    pub fn encode_data_block(&mut self, payload: [u8; 16]) -> [bool; 132] {
        let mut block = [false; 132];
        for (header_bit, slot) in block.iter_mut().take(4).enumerate() {
            *slot = 0b0011 & (1 << header_bit) != 0;
        }
        for (byte, slots) in payload.iter().zip(block[4..].chunks_exact_mut(8)) {
            for (bit, slot) in slots.iter_mut().enumerate() {
                *slot = self.process_bit(byte & (1 << bit) != 0);
            }
        }
        block
    }

    /// Decodes a 132-bit USB 3.2 Gen 2 data block and advances the scrambler through its payload.
    ///
    /// # Errors
    /// Returns [`Gen2Error::InvalidDataHeader`] unless the header is the data-block header `0011`.
    pub fn decode_data_block(&mut self, block: &[bool; 132]) -> Result<[u8; 16], Gen2Error> {
        let header = block
            .iter()
            .take(4)
            .enumerate()
            .fold(0_u8, |value, (bit, &set)| value | (u8::from(set) << bit));
        if header != 0b0011 {
            return Err(Gen2Error::InvalidDataHeader(header));
        }
        let mut payload = [0_u8; 16];
        for (byte, slots) in payload.iter_mut().zip(block[4..].chunks_exact(8)) {
            for (bit, &encoded) in slots.iter().enumerate() {
                *byte |= u8::from(self.process_bit(encoded)) << bit;
            }
        }
        Ok(payload)
    }
}

fn advance(state: u32) -> u32 {
    let msb = state & (1 << 22) != 0;
    let shifted = (state << 1) & LFSR_MASK;
    let feedback = if msb {
        shifted ^ LFSR_POLYNOMIAL
    } else {
        shifted
    };
    feedback | u32::from(msb)
}
