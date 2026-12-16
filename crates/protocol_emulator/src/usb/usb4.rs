// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! USB4 routing, logical transport formats, wire credits and host frame integrity.
//! Software packet boundaries are not a physical USB4 controller.
//!
//! The [USB4 Specification v2.0, November 2025](https://www.usb.org/document-library/usb4r-specification)
//! sections 5.1.2.1, 5.2.2–5.2.4 and Appendix A define the header HEC, HopID allocation,
//! per-ingress routing table, and HopID/HEC rewrite modeled here. An output HopID is the next
//! ingress HopID on a link. Each direction needs its own entries.
//!
//! This is a bounded snapshot: at most 63 non-control adapters and 63 × 127 path entries.
//! Disabled entries retain their allocation until explicitly released. An inactive tunneled path or
//! an input above the adapter's maximum produces a typed diagnostic; a real router drops such a
//! packet without an on-wire error response. Low HopIDs on non-host adapters are outside this
//! tunneled-path model and can instead identify link-management traffic.
//!
//! The caller must choose the effective ingress adapter, including Lane 0 for an aggregated link,
//! and verify adapter connectivity, router/adapter capabilities and the next ingress adapter's
//! HopID limit. This snapshot does not enable protocol adapters or implement control and
//! link-management routing. The [`packet`] and
//! [`transport`] modules add bounded payload assembly and explicit host packet-slot accounting,
//! not on-wire credit messages. Separately, [`wire`] implements Transport Layer DW formats
//! and credit ECC, [`credits`] implements real per-link wire counters, and [`host_frame`]
//! implements Host Interface frame packetization/CRC32C. [`configuration`] adds bounded
//! observed topology and serialized, CRC-checked domain Read/Write transactions. [`path`]
//! drives actual remote Lane Path setup/Valid-clear writes and Pending Packets reads, with
//! exclusive entry reservations and the required 2us quiet interval before reuse (§5.4).
//! Its setup is not automatically mirrored into this routing snapshot: update the snapshot
//! only after successful setup and disable forwarding before requesting teardown.
//! [`discovery`] walks selected Router/Adapter capability lists through actual reads and
//! derives routing limits. [`notifications`] validates ordered events and builds exact
//! acknowledgements without inventing request correlation or topology changes.
//! [`initialization::RouterSetup`] enumerates one genuinely observed route, inventories
//! its effective adapters, checks the restricted TMU-Off policy and configures device
//! tunneling permissions. [`capabilities::NotificationSetup`] performs actual Get/Set/Get
//! operations before enabling notification sequence handling. [`tunnel::GenXTunnel`]
//! installs and drains an exclusive, adjacent-router USB3 Gen X tunnel using four real
//! path entries, protocol enable writes, and independent 2us/500ms reuse bounds.
//!
//! These schedulers require the caller to dispatch every returned request at the supplied
//! monotonic timestamp and feed back actual, CRC-protected replies. Configuration ACKs
//! establish register completion, not successful end-to-end USB3 traffic. They retain
//! uncertain reservations after failures; only confirmed drain or real removal releases
//! them. The routing snapshot above is still updated separately, after confirmed setup.
//! Physical topology discovery/port unlocking, domain-wide TMU synchronization, multihop
//! allocation, PCIe/DP/Gen T admission, notification recovery policy and hardware register
//! side effects remain outside this implementation. No PHY or full USB4 compliance is implied.

/// Response-driven Get/Set Capabilities and verified notification sequence setup.
pub mod capabilities;
/// Domain topology and serialized, CRC-protected configuration transactions.
pub mod configuration;
/// Per-link wire credit counters, transmit gating and bounded dedicated ingress buffers.
pub mod credits;
/// Bounded transaction-driven Router/Adapter capability-list discovery.
pub mod discovery;
/// Host Interface frame packetization and end-to-end CRC32C, without descriptor DMA.
pub mod host_frame;
/// Bounded enumeration, adapter inventory, and conservative router initialization.
pub mod initialization;
mod managed;
/// Ordered router notifications, hot-plug events and exact wire acknowledgements.
pub mod notifications;
/// Bounded tunneled payloads and lower-link frame assembly.
pub mod packet;
/// Response-driven remote Lane Path setup, drain polling and safe reuse.
pub mod path;
/// Queued host transport with explicit receiver-slot credit ownership.
pub mod transport;
/// Exclusive adjacent-router USB3 Gen X path and adapter lifecycle.
pub mod tunnel;
/// Specification-defined transport DW layouts, padding and credit-message ECC.
pub mod wire;

use std::collections::{HashMap, hash_map::Entry};

const HOP_MASK: u32 = 0x007f_0000;
const SUPPLEMENTAL_ID: u32 = 0x0800_0000;
const HEC_MASK: u32 = 0xff;

/// Identifies a modeled non-control adapter by its six-bit adapter number, from 1 to 63.
///
/// Adapter zero is the Control Adapter, which is outside this tunneled-path model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AdapterNumber(u8);

impl AdapterNumber {
    /// Checks a non-control adapter number.
    ///
    /// # Errors
    /// Returns [`Usb4Error::AdapterNumberOutOfRange`] for zero or values above 63.
    pub const fn new(value: u8) -> Result<Self, Usb4Error> {
        if value == 0 || value > 63 {
            return Err(Usb4Error::AdapterNumberOutOfRange(value));
        }
        Ok(Self(value))
    }

    /// Returns the six-bit adapter number.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// Holds a seven-bit transport-layer HopID, including the reserved value zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HopId(u8);

impl HopId {
    /// Checks that a HopID fits the transport-header and path-entry fields.
    ///
    /// # Errors
    /// Returns [`Usb4Error::HopIdOutOfRange`] for values above 127.
    pub const fn new(value: u8) -> Result<Self, Usb4Error> {
        if value > 127 {
            return Err(Usb4Error::HopIdOutOfRange(value));
        }
        Ok(Self(value))
    }

    /// Returns the seven-bit HopID.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// The routing-relevant capabilities of a non-control adapter.
///
/// These limits are supplied by the caller, normally from Adapter Configuration Space. This type
/// does not validate device-specific minimums, adapter numbering, or actual router connectivity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AdapterCapabilities {
    /// A selected Lane Adapter; for an aggregated link, the caller selects Lane 0.
    Lane {
        /// Highest supported ingress HopID.
        max_input: HopId,
        /// Highest supported egress HopID.
        max_output: HopId,
    },
    /// A USB3, PCIe or DisplayPort Protocol Adapter.
    Protocol {
        /// Highest supported ingress HopID.
        max_input: HopId,
        /// Highest supported egress HopID.
        max_output: HopId,
    },
    /// A Host Interface Adapter, whose input and output maxima are equal.
    HostInterface {
        /// Highest supported ingress and egress HopID.
        max_hop: HopId,
    },
}

impl AdapterCapabilities {
    const fn first_tunneled_hop(self) -> HopId {
        match self {
            Self::Lane { .. } | Self::Protocol { .. } => HopId(8),
            Self::HostInterface { .. } => HopId(1),
        }
    }

    const fn max_input(self) -> HopId {
        match self {
            Self::Lane { max_input, .. } | Self::Protocol { max_input, .. } => max_input,
            Self::HostInterface { max_hop } => max_hop,
        }
    }

    const fn max_output(self) -> HopId {
        match self {
            Self::Lane { max_output, .. } | Self::Protocol { max_output, .. } => max_output,
            Self::HostInterface { max_hop } => max_hop,
        }
    }
}

/// A path entry's Valid state for new software routing lookups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PathState {
    /// The path entry participates in routing.
    Enabled,
    /// New packets on the path are dropped; its software allocation remains reserved.
    Disabled,
}

/// Reports malformed headers, invalid routing configuration, or a modeled packet drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Usb4Error {
    /// Zero denotes the Control Adapter; values above 63 do not fit the adapter field.
    #[error("adapter number {0} is outside the modeled range 1..=63")]
    AdapterNumberOutOfRange(u8),
    /// The HopID does not fit the seven-bit field.
    #[error("HopID {0} exceeds 127")]
    HopIdOutOfRange(u8),
    /// The protocol-defined header field does not fit four bits.
    #[error("protocol-defined field {0} exceeds 15")]
    ProtocolFieldOutOfRange(u8),
    /// A tunneled packet's payload length must be between 1 and 256 bytes.
    #[error("tunneled payload length {0} is outside 1..=256")]
    PayloadLengthOutOfRange(u16),
    /// HopID zero identifies Control Packets, not Tunneled Packets.
    #[error("HopID zero is not a tunneled path")]
    ControlHopId,
    /// A Tunneled Packet cannot set the Supplemental ID bit.
    #[error("Supplemental ID is set in a tunneled header")]
    SupplementalIdSet,
    /// No valid header could be found by accepting or correcting one bit of this input.
    #[error("transport header 0x{received:08x} has an uncorrectable HEC")]
    UncorrectableHec {
        /// The received 32-bit header before correction.
        received: u32,
    },
    /// An adapter number was registered more than once.
    #[error("adapter {0:?} is already registered")]
    AdapterAlreadyRegistered(AdapterNumber),
    /// A requested adapter is absent from the software model.
    #[error("adapter {0:?} is not registered")]
    UnknownAdapter(AdapterNumber),
    /// The ingress HopID is reserved for this adapter type or exceeds its input maximum.
    #[error("input HopID {hop:?} is not supported by adapter {adapter:?}")]
    InputHopUnsupported {
        /// The ingress adapter.
        adapter: AdapterNumber,
        /// The rejected input HopID.
        hop: HopId,
    },
    /// The egress HopID is reserved for this adapter type or exceeds its output maximum.
    #[error("output HopID {hop:?} is not supported by adapter {adapter:?}")]
    OutputHopUnsupported {
        /// The egress adapter.
        adapter: AdapterNumber,
        /// The rejected output HopID.
        hop: HopId,
    },
    /// An entry already occupies this ingress-adapter and input-HopID pair.
    #[error("path {input:?} on ingress adapter {ingress:?} is already configured")]
    PathAlreadyConfigured {
        /// The ingress adapter.
        ingress: AdapterNumber,
        /// The input HopID.
        input: HopId,
    },
    /// Another retained entry already uses this egress-adapter and output-HopID pair.
    #[error("output HopID {hop:?} is already allocated on adapter {adapter:?}")]
    OutputHopInUse {
        /// The egress adapter.
        adapter: AdapterNumber,
        /// The conflicting output HopID.
        hop: HopId,
    },
    /// No software path entry exists for the given input.
    #[error("path {input:?} on ingress adapter {ingress:?} is not configured")]
    PathNotConfigured {
        /// The ingress adapter.
        ingress: AdapterNumber,
        /// The input HopID.
        input: HopId,
    },
    /// A retained entry must be disabled before its software allocation can be released.
    #[error("path {input:?} on ingress adapter {ingress:?} is still enabled")]
    PathStillEnabled {
        /// The ingress adapter.
        ingress: AdapterNumber,
        /// The input HopID.
        input: HopId,
    },
    /// The path's Valid state is clear, including the default for an absent entry.
    #[error("path {input:?} on ingress adapter {ingress:?} is inactive; packet dropped")]
    InactivePath {
        /// The ingress adapter.
        ingress: AdapterNumber,
        /// The input HopID.
        input: HopId,
    },
}

/// A validated 32-bit Tunneled Packet header, with the HEC in bits 7:0.
///
/// The raw integer uses the bit positions in USB4 Specification Table 5-2, not host byte order.
/// Reserved bits received by [`Self::decode`] are retained when a path changes the HopID. Packet
/// classification also depends on the ingress adapter: a low HopID may be link-management traffic
/// on a Lane Adapter even when this type accepts it for use with a Host Interface Adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TunneledHeader(u32);

impl TunneledHeader {
    /// Creates a header with zero reserved bits and a freshly calculated HEC.
    ///
    /// `protocol_field` is the four-bit field interpreted by the protocol adapter. `payload_length`
    /// is the unpadded length in bytes; 256 is represented by zero in the header.
    ///
    /// # Errors
    /// Returns [`Usb4Error::ProtocolFieldOutOfRange`], [`Usb4Error::ControlHopId`] or
    /// [`Usb4Error::PayloadLengthOutOfRange`] if a field cannot describe a Tunneled Packet.
    pub const fn new(
        protocol_field: u8,
        hop: HopId,
        payload_length: u16,
    ) -> Result<Self, Usb4Error> {
        if protocol_field > 15 {
            return Err(Usb4Error::ProtocolFieldOutOfRange(protocol_field));
        }
        if hop.0 == 0 {
            return Err(Usb4Error::ControlHopId);
        }
        if payload_length == 0 || payload_length > 256 {
            return Err(Usb4Error::PayloadLengthOutOfRange(payload_length));
        }
        let encoded_length = if payload_length == 256 {
            0
        } else {
            payload_length as u32
        };
        let fields =
            ((protocol_field as u32) << 28) | ((hop.0 as u32) << 16) | (encoded_length << 8);
        Ok(Self(fields | header_hec(fields) as u32))
    }

    /// Validates a received header and corrects a single erroneous bit, including in its HEC.
    ///
    /// As with any error-correcting code, some multi-bit errors can resemble a valid header or a
    /// correctable single-bit error. Error counters, notification packets and recovery are not
    /// modeled. Header correction precedes the Tunneled Packet type checks.
    ///
    /// # Errors
    /// Returns [`Usb4Error::UncorrectableHec`] if no single-bit correction produces a valid HEC,
    /// [`Usb4Error::SupplementalIdSet`] for a non-tunneled Supplemental ID, or
    /// [`Usb4Error::ControlHopId`] for a Control Packet.
    pub fn decode(received: u32) -> Result<Self, Usb4Error> {
        let corrected = correct_header(received)?;
        if corrected & SUPPLEMENTAL_ID != 0 {
            return Err(Usb4Error::SupplementalIdSet);
        }
        let header = Self(corrected);
        if header.hop_id().0 == 0 {
            return Err(Usb4Error::ControlHopId);
        }
        Ok(header)
    }

    /// Returns the complete header with its current HEC.
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the header's seven-bit HopID.
    #[must_use]
    pub const fn hop_id(self) -> HopId {
        HopId(self.0.to_be_bytes()[1] & 0x7f)
    }

    /// Returns the unpadded payload length, decoding zero as 256 bytes.
    #[must_use]
    pub const fn payload_length(self) -> u16 {
        let encoded = self.0.to_be_bytes()[2];
        if encoded == 0 { 256 } else { encoded as u16 }
    }

    const fn with_hop_id(self, hop: HopId) -> Self {
        let fields = (self.0 & !(HOP_MASK | HEC_MASK)) | ((hop.0 as u32) << 16);
        Self(fields | header_hec(fields) as u32)
    }
}

const fn header_hec(header: u32) -> u8 {
    let bytes = header.to_be_bytes();
    let mut checksum = 0_u8;
    let mut byte_index = 0;
    while byte_index < 3 {
        checksum ^= bytes[byte_index];
        let mut bit_index = 0;
        while bit_index < 8 {
            checksum = if checksum & 0x80 == 0 {
                checksum << 1
            } else {
                (checksum << 1) ^ 0x07
            };
            bit_index += 1;
        }
        byte_index += 1;
    }
    checksum ^ 0x55
}

fn correct_header(received: u32) -> Result<u32, Usb4Error> {
    if header_hec(received) == received.to_le_bytes()[0] {
        return Ok(received);
    }
    for bit in 0..u32::BITS {
        let candidate = received ^ (1_u32 << bit);
        if header_hec(candidate) == candidate.to_le_bytes()[0] {
            return Ok(candidate);
        }
    }
    Err(Usb4Error::UncorrectableHec { received })
}

#[derive(Clone, Copy, Debug)]
struct PathEntry {
    output_adapter: AdapterNumber,
    output_hop: HopId,
    state: PathState,
}

/// The egress choice and rewritten header from a successful tunneled-path lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoutedHeader {
    /// The adapter to which the header and its unchanged payload would be forwarded.
    pub output_adapter: AdapterNumber,
    /// The header with its new HopID and recomputed HEC; all other bits are preserved.
    pub header: TunneledHeader,
}

/// A bounded, software-only routing and HopID-allocation snapshot for one USB4 router.
///
/// Registration does not imply that a real router implements the registered adapters or can route
/// between them. Configuration checks local HopID limits and allocation uniqueness only; the
/// caller must separately validate connectivity, downstream limits, QoS and hardware setup.
#[derive(Debug, Default)]
pub struct Usb4Router {
    adapters: HashMap<AdapterNumber, AdapterCapabilities>,
    paths: HashMap<(AdapterNumber, HopId), PathEntry>,
}

impl Usb4Router {
    /// Creates an empty routing snapshot; absent path entries have Valid clear.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the immutable routing limits for one non-control adapter.
    ///
    /// # Errors
    /// Returns [`Usb4Error::AdapterAlreadyRegistered`] if the number is already present. On error
    /// the existing capabilities are unchanged.
    pub fn register_adapter(
        &mut self,
        number: AdapterNumber,
        capabilities: AdapterCapabilities,
    ) -> Result<(), Usb4Error> {
        match self.adapters.entry(number) {
            Entry::Occupied(_) => Err(Usb4Error::AdapterAlreadyRegistered(number)),
            Entry::Vacant(entry) => {
                entry.insert(capabilities);
                Ok(())
            }
        }
    }

    /// Installs one enabled, directional path entry with a locally unique output allocation.
    ///
    /// A disabled entry remains allocated and cannot be overwritten. For Lane Adapter egress,
    /// the caller must also verify that `output_hop` fits the next ingress adapter's maximum.
    /// This changes only the software snapshot, not hardware Path Configuration Space.
    ///
    /// # Errors
    /// Returns [`Usb4Error::UnknownAdapter`], [`Usb4Error::InputHopUnsupported`],
    /// [`Usb4Error::OutputHopUnsupported`], [`Usb4Error::PathAlreadyConfigured`] or
    /// [`Usb4Error::OutputHopInUse`]. No state changes on error.
    pub fn install_path(
        &mut self,
        ingress: AdapterNumber,
        input_hop: HopId,
        output_adapter: AdapterNumber,
        output_hop: HopId,
    ) -> Result<(), Usb4Error> {
        self.validate_input(ingress, input_hop)?;
        self.validate_output(output_adapter, output_hop)?;
        let key = (ingress, input_hop);
        if self.paths.contains_key(&key) {
            return Err(Usb4Error::PathAlreadyConfigured {
                ingress,
                input: input_hop,
            });
        }
        if self
            .paths
            .values()
            .any(|path| path.output_adapter == output_adapter && path.output_hop == output_hop)
        {
            return Err(Usb4Error::OutputHopInUse {
                adapter: output_adapter,
                hop: output_hop,
            });
        }
        self.paths.insert(
            key,
            PathEntry {
                output_adapter,
                output_hop,
                state: PathState::Enabled,
            },
        );
        Ok(())
    }

    /// Changes the Valid state used for future lookups without releasing the allocation.
    ///
    /// This is only a snapshot operation. Before re-enabling a hardware path, the caller must
    /// complete the applicable teardown, pending-packet polling and minimum delay externally.
    ///
    /// # Errors
    /// Returns [`Usb4Error::PathNotConfigured`] if no entry exists for this input.
    pub fn set_path_state(
        &mut self,
        ingress: AdapterNumber,
        input_hop: HopId,
        state: PathState,
    ) -> Result<(), Usb4Error> {
        let path =
            self.paths
                .get_mut(&(ingress, input_hop))
                .ok_or(Usb4Error::PathNotConfigured {
                    ingress,
                    input: input_hop,
                })?;
        path.state = state;
        Ok(())
    }

    /// Releases a disabled entry and its output HopID allocation from the software snapshot.
    ///
    /// This does not perform or prove completion of hardware teardown. The caller is responsible
    /// for satisfying all hardware sequencing requirements before actually reusing the resources.
    ///
    /// # Errors
    /// Returns [`Usb4Error::PathNotConfigured`] if absent or [`Usb4Error::PathStillEnabled`] if
    /// Valid is still set. On error the entry remains unchanged.
    pub fn release_path(
        &mut self,
        ingress: AdapterNumber,
        input_hop: HopId,
    ) -> Result<(), Usb4Error> {
        match self.paths.entry((ingress, input_hop)) {
            Entry::Vacant(_) => Err(Usb4Error::PathNotConfigured {
                ingress,
                input: input_hop,
            }),
            Entry::Occupied(entry) if entry.get().state == PathState::Enabled => {
                Err(Usb4Error::PathStillEnabled {
                    ingress,
                    input: input_hop,
                })
            }
            Entry::Occupied(entry) => {
                entry.remove();
                Ok(())
            }
        }
    }

    /// Looks up a validated Tunneled Packet header and rewrites its HopID and HEC.
    ///
    /// The payload is not an argument and must be forwarded unchanged by the caller. This is an
    /// immediate routing decision, not a queue, hardware transmission, or complete path setup.
    ///
    /// # Errors
    /// Returns [`Usb4Error::UnknownAdapter`], [`Usb4Error::InputHopUnsupported`] or
    /// [`Usb4Error::InactivePath`]. An inactive tunneled path or input above the adapter's maximum
    /// corresponds to a packet drop, not an on-wire error response. Low HopIDs on non-host adapters
    /// are outside this model; a Lane Adapter handles them as link-management traffic instead.
    pub fn route_header(
        &self,
        ingress: AdapterNumber,
        header: TunneledHeader,
    ) -> Result<RoutedHeader, Usb4Error> {
        let input_hop = header.hop_id();
        self.validate_input(ingress, input_hop)?;
        let path = self
            .paths
            .get(&(ingress, input_hop))
            .filter(|path| path.state == PathState::Enabled)
            .ok_or(Usb4Error::InactivePath {
                ingress,
                input: input_hop,
            })?;
        Ok(RoutedHeader {
            output_adapter: path.output_adapter,
            header: header.with_hop_id(path.output_hop),
        })
    }

    fn validate_input(&self, adapter: AdapterNumber, hop: HopId) -> Result<(), Usb4Error> {
        let capabilities = self
            .adapters
            .get(&adapter)
            .copied()
            .ok_or(Usb4Error::UnknownAdapter(adapter))?;
        if hop.0 < capabilities.first_tunneled_hop().0 || hop.0 > capabilities.max_input().0 {
            return Err(Usb4Error::InputHopUnsupported { adapter, hop });
        }
        Ok(())
    }

    fn validate_output(&self, adapter: AdapterNumber, hop: HopId) -> Result<(), Usb4Error> {
        let capabilities = self
            .adapters
            .get(&adapter)
            .copied()
            .ok_or(Usb4Error::UnknownAdapter(adapter))?;
        if hop.0 < capabilities.first_tunneled_hop().0 || hop.0 > capabilities.max_output().0 {
            return Err(Usb4Error::OutputHopUnsupported { adapter, hop });
        }
        Ok(())
    }
}
