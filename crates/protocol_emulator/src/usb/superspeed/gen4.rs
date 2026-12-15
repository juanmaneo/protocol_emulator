// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! USB4 Gen 4 11-bit binary/ternary symbol mapping and RS(504,480) encoding/error correction.
//!
//! This module does not implement link training, symbol distribution, ordered sets, ternary wire
//! levels, transmitter distribution, ordered-set sideband or router/tunnel behavior.

/// Holds whether an 11-bit symbol is payload data or a marked control symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolKind {
    /// A symbol carrying Transport Layer data.
    Data,
    /// A symbol carrying an Ordered Set control value.
    Control,
}

/// Holds one 11-bit binary symbol and whether it represents data or control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gen4BinarySymbol {
    /// A Transport Layer data symbol.
    Data(u16),
    /// An Ordered Set control symbol.
    Control(u16),
}

/// Holds a validated seven-trit Gen 4 symbol and its software-side control marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gen4TernarySymbol {
    trits: [u8; 7],
    kind: SymbolKind,
    binary: u16,
}

impl Gen4TernarySymbol {
    /// Creates a ternary symbol after checking that its trits decode for the given symbol kind.
    ///
    /// # Errors
    /// Returns [`Gen4Error::InvalidTrit`] or [`Gen4Error::UndefinedTernarySymbol`] when the trits do
    /// not represent a binary symbol of `kind`.
    pub fn new(trits: [u8; 7], kind: SymbolKind) -> Result<Self, Gen4Error> {
        let binary = ternary_to_binary(trits, kind)?;
        Ok(Self {
            trits,
            kind,
            binary,
        })
    }

    /// Returns the seven trits in transmission order.
    pub const fn trits(self) -> [u8; 7] {
        self.trits
    }

    /// Returns the software-side data/control marker.
    pub const fn kind(self) -> SymbolKind {
        self.kind
    }

    /// Returns the validated 11-bit binary symbol represented by these trits and marker.
    pub const fn binary_value(self) -> u16 {
        self.binary
    }
}

/// Reports invalid USB4 Gen 4 binary symbols, ternary symbols or RS-FEC blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Gen4Error {
    /// An input symbol exceeds eleven bits.
    #[error("Gen 4 binary symbol 0x{0:04X} exceeds eleven bits")]
    BinarySymbolOutOfRange(u16),
    /// A trit must be 0, 1 or 2.
    #[error("ternary symbol trit {index} has invalid value {value}")]
    InvalidTrit { index: u8, value: u8 },
    /// No binary symbol maps to the supplied ternary value and kind.
    #[error("ternary symbol does not map to a Gen 4 binary symbol")]
    UndefinedTernarySymbol,
    /// An RS-FEC input or redundancy symbol exceeds eleven bits.
    #[error("RS-FEC symbol {index} has value 0x{value:04X}, exceeding eleven bits")]
    RsSymbolOutOfRange { index: usize, value: u16 },
    /// A received block's parity differs from the generated parity.
    #[error("RS-FEC parity symbol {index} is {received}, expected {expected}")]
    RsParityMismatch {
        index: usize,
        received: u16,
        expected: u16,
    },
    /// The block has more than twelve errors or cannot be corrected as a valid codeword.
    #[error("RS-FEC block is not correctable")]
    RsUncorrectable,
}

/// Converts one 11-bit binary symbol to its seven-trit Gen 4 representation.
///
/// Ternary trits are returned most-significant first, matching transmission order. Control symbols
/// use the Gen 4 control-marking substitution.
///
/// # Errors
/// Returns [`Gen4Error::BinarySymbolOutOfRange`] if `symbol` exceeds eleven bits.
pub const fn binary_to_ternary(symbol: u16, kind: SymbolKind) -> Result<[u8; 7], Gen4Error> {
    if symbol > 0x07ff {
        return Err(Gen4Error::BinarySymbolOutOfRange(symbol));
    }
    Ok(encode_symbol(symbol, kind))
}

/// Converts one seven-trit Gen 4 symbol back to its 11-bit binary value.
///
/// # Errors
/// Returns [`Gen4Error::InvalidTrit`] for a trit above 2, or
/// [`Gen4Error::UndefinedTernarySymbol`] if the trits do not encode a symbol of `kind`.
pub fn ternary_to_binary(trits: [u8; 7], kind: SymbolKind) -> Result<u16, Gen4Error> {
    for (index, value) in trits.iter().copied().enumerate() {
        if value > 2 {
            return Err(Gen4Error::InvalidTrit {
                index: index as u8,
                value,
            });
        }
    }
    (0_u16..=0x07ff)
        .find(|&symbol| encode_symbol(symbol, kind) == trits)
        .ok_or(Gen4Error::UndefinedTernarySymbol)
}

/// Encodes 480 data symbols and appends the 24 systematic Gen 4 RS-FEC symbols.
///
/// This produces a 504-symbol block. It does not interleave transmitters or convert symbols to
/// ternary wire levels.
///
/// # Errors
/// Returns [`Gen4Error::RsSymbolOutOfRange`] if any input symbol exceeds eleven bits.
pub fn encode_rs_fec(payload: &[u16; 480]) -> Result<[u16; 504], Gen4Error> {
    for (index, value) in payload.iter().copied().enumerate() {
        if value > 0x07ff {
            return Err(Gen4Error::RsSymbolOutOfRange { index, value });
        }
    }
    let mut block = [0_u16; 504];
    block[..480].copy_from_slice(payload);
    let remainder = rs_redundancy(payload);
    block[480..].copy_from_slice(&remainder);
    Ok(block)
}

/// Verifies the parity of a complete 504-symbol RS-FEC block.
///
/// This detects parity mismatch but does not correct damaged symbols.
///
/// # Errors
/// Returns [`Gen4Error::RsSymbolOutOfRange`] for values above eleven bits, or
/// [`Gen4Error::RsParityMismatch`] for the first incorrect parity symbol.
pub fn verify_rs_fec(block: &[u16; 504]) -> Result<(), Gen4Error> {
    for (index, value) in block.iter().copied().enumerate() {
        if value > 0x07ff {
            return Err(Gen4Error::RsSymbolOutOfRange { index, value });
        }
    }
    let mut payload = [0_u16; 480];
    payload.copy_from_slice(&block[..480]);
    let expected_remainder = rs_redundancy(&payload);
    for (index, (received, expected)) in block[480..]
        .iter()
        .copied()
        .zip(expected_remainder)
        .enumerate()
    {
        if received != expected {
            return Err(Gen4Error::RsParityMismatch {
                index,
                received,
                expected,
            });
        }
    }
    Ok(())
}

/// Encodes a 480-symbol Gen 4 payload into ternary symbols with the 24-symbol RS-FEC suffix.
///
/// The software-side `SymbolKind` marker preserves whether each payload symbol is data or control.
/// The 24 redundancy symbols are marked as data symbols.
///
/// # Errors
/// Returns [`Gen4Error::BinarySymbolOutOfRange`] if a payload value exceeds eleven bits.
pub fn encode_gen4_data_block(
    payload: &[Gen4BinarySymbol; 480],
) -> Result<[Gen4TernarySymbol; 504], Gen4Error> {
    let mut binary = [0_u16; 480];
    for (index, symbol) in payload.iter().copied().enumerate() {
        let value = match symbol {
            Gen4BinarySymbol::Data(value) | Gen4BinarySymbol::Control(value) => value,
        };
        if value > 0x07ff {
            return Err(Gen4Error::BinarySymbolOutOfRange(value));
        }
        binary[index] = value;
    }

    let remainder = rs_redundancy(&binary);
    let mut encoded = [Gen4TernarySymbol {
        trits: [0; 7],
        kind: SymbolKind::Data,
        binary: 0,
    }; 504];
    for ((output, source), value) in encoded
        .iter_mut()
        .zip(payload.iter().copied())
        .zip(binary.iter().copied())
    {
        let kind = match source {
            Gen4BinarySymbol::Data(_) => SymbolKind::Data,
            Gen4BinarySymbol::Control(_) => SymbolKind::Control,
        };
        output.trits = encode_symbol(value, kind);
        output.kind = kind;
        output.binary = value;
    }
    for (output, value) in encoded.iter_mut().skip(480).zip(remainder) {
        output.trits = encode_symbol(value, SymbolKind::Data);
        output.binary = value;
    }
    Ok(encoded)
}

/// Decodes a 504-symbol Gen 4 data block and corrects up to twelve RS-FEC symbol errors.
///
/// # Errors
/// Returns a ternary conversion, symbol-width or RS-FEC error if the block is malformed or outside
/// the correction capability.
pub fn decode_gen4_data_block(encoded: &[Gen4TernarySymbol; 504]) -> Result<[u16; 504], Gen4Error> {
    let mut binary = [0_u16; 504];
    for (output, symbol) in binary.iter_mut().zip(encoded) {
        *output = symbol.binary;
    }
    correct_rs_fec(&mut binary)?;
    Ok(binary)
}

/// Corrects up to twelve erroneous symbols in a complete RS(504,480) block.
///
/// Returns the number of symbols corrected. On error, the input block is unchanged. Inputs beyond
/// the correction limit are not guaranteed to be detected and can decode to another valid codeword.
///
/// # Errors
/// Returns [`Gen4Error::RsSymbolOutOfRange`] if a symbol exceeds eleven bits, or
/// [`Gen4Error::RsUncorrectable`] if the block's error locator cannot be solved within the limit.
pub fn correct_rs_fec(block: &mut [u16; 504]) -> Result<usize, Gen4Error> {
    for (index, value) in block.iter().copied().enumerate() {
        if value > 0x07ff {
            return Err(Gen4Error::RsSymbolOutOfRange { index, value });
        }
    }
    let syndromes = rs_syndromes(block);
    if syndromes.iter().all(|&value| value == 0) {
        return Ok(0);
    }

    let (locator, degree) = berlekamp_massey(&syndromes);
    let mut positions = Vec::new();
    let mut locations = Vec::new();
    for (position, exponent) in (0_usize..504).zip((0_u32..504).rev()) {
        let location = gf_power(2, exponent);
        let inverse = gf_power(location, 2046);
        if evaluate_polynomial(&locator, degree, inverse) == 0 {
            positions.push(position);
            locations.push(location);
        }
    }
    let magnitudes = solve_error_magnitudes(&locations, &syndromes);
    let mut corrected = *block;
    for (position, magnitude) in positions.iter().copied().zip(magnitudes) {
        corrected[position] ^= magnitude;
    }
    // Validate the tentative word before committing, even when only some locator roots exist.
    if rs_syndromes(&corrected).iter().any(|&value| value != 0) || positions.len() != degree {
        return Err(Gen4Error::RsUncorrectable);
    }
    *block = corrected;
    Ok(positions.len())
}

const fn encode_symbol(symbol: u16, kind: SymbolKind) -> [u8; 7] {
    let group_a = ((symbol >> 9) & 0b11) as u8;
    let group_b = ((symbol >> 6) & 0b111) as u8;
    let group_c = ((symbol >> 3) & 0b111) as u8;
    let group_d = (symbol & 0b111) as u8;
    let mut trits = if 3 != group_a {
        let b = convert_three_bits(group_b);
        let c = convert_three_bits(group_c);
        let d = convert_three_bits(group_d);
        [group_a, b[0], b[1], c[0], c[1], d[0], d[1]]
    } else {
        let a = match group_b {
            0 | 3 | 6 => 0,
            1 | 4 => 1,
            _ => 2,
        };
        let c = convert_three_bits(group_c);
        let d = convert_three_bits(group_d);
        let b_trits = if 6 <= group_b { [1, 1] } else { c };
        let c_trits = if group_b <= 2 {
            d
        } else if group_b <= 5 {
            [1, 1]
        } else {
            c
        };
        let d_trits = if group_b <= 2 { [1, 1] } else { d };
        [
            a, b_trits[0], b_trits[1], c_trits[0], c_trits[1], d_trits[0], d_trits[1],
        ]
    };
    if let SymbolKind::Control = kind {
        if trits[0] == 2 && trits[1] == 1 && trits[2] == 0 {
            trits[0] = 1;
            trits[1] = 1;
            trits[2] = 1;
        }
    }
    trits
}

const fn convert_three_bits(value: u8) -> [u8; 2] {
    match value {
        0 => [0, 0],
        1 => [0, 1],
        2 => [0, 2],
        3 => [1, 0],
        4 => [1, 2],
        5 => [2, 0],
        6 => [2, 1],
        _ => [2, 2],
    }
}

fn rs_redundancy(payload: &[u16; 480]) -> [u16; 24] {
    let mut remainder = [0_u16; 24];
    for symbol in payload.iter().copied() {
        let feedback = symbol ^ remainder[0];
        remainder.rotate_left(1);
        remainder[23] = 0;
        for (value, coefficient) in remainder.iter_mut().zip(RS_GENERATOR.iter().skip(1)) {
            *value ^= gf_multiply(feedback, *coefficient);
        }
    }
    remainder
}

fn rs_syndromes(block: &[u16; 504]) -> [u16; 24] {
    let mut syndromes = [0_u16; 24];
    for (syndrome, exponent) in syndromes.iter_mut().zip(0_u32..24) {
        let root = gf_power(2, exponent);
        *syndrome = block
            .iter()
            .copied()
            .fold(0, |value, symbol| gf_multiply(value, root) ^ symbol);
    }
    syndromes
}

fn berlekamp_massey(syndromes: &[u16; 24]) -> ([u16; 25], usize) {
    let mut locator = [0_u16; 25];
    let mut previous_locator = [0_u16; 25];
    locator[0] = 1;
    previous_locator[0] = 1;
    let mut degree = 0;
    let mut shift = 1;
    let mut previous_discrepancy = 1;

    for (step, &syndrome) in syndromes.iter().enumerate() {
        let mut discrepancy = syndrome;
        for (index, &coefficient) in locator.iter().enumerate().take(degree + 1).skip(1) {
            discrepancy ^= gf_multiply(coefficient, syndromes[step - index]);
        }
        if discrepancy == 0 {
            shift += 1;
            continue;
        }

        let saved_locator = locator;
        let scale = gf_multiply(discrepancy, gf_power(previous_discrepancy, 2046));
        for (index, &coefficient) in previous_locator.iter().enumerate().take(25 - shift) {
            locator[index + shift] ^= gf_multiply(scale, coefficient);
        }
        if 2 * degree <= step {
            degree = step + 1 - degree;
            previous_locator = saved_locator;
            previous_discrepancy = discrepancy;
            shift = 1;
        } else {
            shift += 1;
        }
    }
    (locator, degree)
}

fn evaluate_polynomial(coefficients: &[u16; 25], degree: usize, value: u16) -> u16 {
    coefficients
        .iter()
        .take(degree + 1)
        .rev()
        .fold(0, |result, coefficient| {
            gf_multiply(result, value) ^ coefficient
        })
}

fn solve_error_magnitudes(locations: &[u16], syndromes: &[u16; 24]) -> Vec<u16> {
    locations
        .iter()
        .enumerate()
        .map(|(location_index, &location)| {
            let mut polynomial = vec![1_u16];
            let mut denominator = 1_u16;
            for (other_index, &other_location) in locations.iter().enumerate() {
                if location_index != other_index {
                    denominator = gf_multiply(denominator, location ^ other_location);
                    let mut next = vec![0_u16; polynomial.len() + 1];
                    for (degree, &coefficient) in polynomial.iter().enumerate() {
                        next[degree] ^= gf_multiply(coefficient, other_location);
                        next[degree + 1] ^= coefficient;
                    }
                    polynomial = next;
                }
            }
            let scale = gf_power(denominator, 2046);
            polynomial
                .iter()
                .zip(syndromes.iter())
                .fold(0, |magnitude, (coefficient, syndrome)| {
                    magnitude ^ gf_multiply(gf_multiply(*coefficient, scale), *syndrome)
                })
        })
        .collect()
}

fn gf_power(mut value: u16, mut exponent: u32) -> u16 {
    let mut result = 1_u16;
    while exponent != 0 {
        if exponent & 1 != 0 {
            result = gf_multiply(result, value);
        }
        value = gf_multiply(value, value);
        exponent >>= 1;
    }
    result
}

fn gf_multiply(left: u16, right: u16) -> u16 {
    let mut result = 0_u16;
    let mut multiplicand = left;
    let mut multiplier = right;
    for _ in 0..11 {
        if multiplier & 1 != 0 {
            result ^= multiplicand;
        }
        multiplier >>= 1;
        let carry = multiplicand & 0x0400 != 0;
        multiplicand = (multiplicand << 1) & 0x07ff;
        if carry {
            multiplicand ^= 0x0005;
        }
    }
    result
}

const RS_GENERATOR: [u16; 25] = [
    1, 1984, 701, 1575, 1495, 996, 1879, 1362, 979, 1524, 640, 897, 645, 1812, 1605, 1096, 1173,
    173, 1891, 286, 1498, 457, 1788, 722, 1455,
];
