// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Router events and connection-manager acknowledgements: USB4 v2.0 November 2025,
//! Tables 6-6 through 6-9 and 6-12, §§6.6 and 6.8. Event processing is ordered per
//! observed router. Legacy notifications have no reliable duplicate identifier;
//! sequenced notifications can suppress retransmissions while still acknowledging them.
//!
//! Events contain no configuration-request SN. They are delivered to policy, never
//! guessed to be a successful response or correlated with a later request. Hot-plug
//! events identify an Adapter, not necessarily Lane 0; topology enumeration/removal
//! needs the caller's actual port mapping. No physical connection is invented here.
use super::configuration::{ConfigError, TopologyId, decode_control, encode_control};
use super::{AdapterNumber, Usb4Error};

/// Defined router-originated Table 6-12 notifications. HP_ACK is manager-originated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
#[non_exhaustive]
pub enum EventCode {
    /// Control routing encountered an unconnected Adapter.
    ConnectionError = 0,
    /// Link error; Event Info identifies the Adapter.
    LinkError = 1,
    /// Register range error; writes may already have partially executed.
    AddressError = 2,
    /// Invalid or unsupported Adapter.
    AdapterError = 4,
    /// Request reached a different enumerated domain.
    EnumeratedDomainError = 8,
    /// Request reached an unenumerated domain.
    UnenumeratedDomainError = 9,
    /// Configuration request length error.
    LengthError = 11,
    /// Uncorrectable transport header HEC.
    HeaderError = 12,
    /// Flow-control buffer error.
    FlowControlError = 13,
    /// A Lane failed to reach CL0 within its training deadline.
    PlugError = 14,
    /// Control routing encountered a locked Adapter.
    LockedAdapter = 15,
    /// DP bandwidth event; Event Info identifies DP IN.
    DisplayPortBandwidth = 32,
    /// Router operation/ready completion; Event Info is 0..=3.
    RouterOperationComplete = 33,
    /// Port operation completion; Event Info identifies Lane 0.
    PortOperationComplete = 34,
    /// PCIe wake request; Event Info is zero.
    PcieWake = 35,
    /// DP connection/IRQ event; Event Info carries connector and flags.
    DisplayPortConnection = 36,
    /// DP transmitter discovery; Event Info identifies DP IN.
    DisplayPortDiscovery = 37,
    /// Gen 4 link recovery completion; Event Info identifies Lane 0.
    LinkRecovery = 38,
    /// Asymmetric transition completion; Event Info identifies Lane 0.
    AsymmetricLink = 39,
}
impl EventCode {
    /// Returns the exact on-wire event code.
    #[must_use]
    pub const fn raw(self) -> u8 {
        self as u8
    }

    /// Whether §6.6 requires a Notification Acknowledgement from a Ver. 2 manager.
    #[must_use]
    pub const fn requires_acknowledgement(self) -> bool {
        matches!(
            self,
            Self::LinkError
                | Self::HeaderError
                | Self::FlowControlError
                | Self::PlugError
                | Self::DisplayPortBandwidth
                | Self::PcieWake
                | Self::DisplayPortConnection
                | Self::DisplayPortDiscovery
        )
    }
    const fn decode(value: u8) -> Result<Self, EventError> {
        match value {
            0 => Ok(Self::ConnectionError),
            1 => Ok(Self::LinkError),
            2 => Ok(Self::AddressError),
            4 => Ok(Self::AdapterError),
            8 => Ok(Self::EnumeratedDomainError),
            9 => Ok(Self::UnenumeratedDomainError),
            11 => Ok(Self::LengthError),
            12 => Ok(Self::HeaderError),
            13 => Ok(Self::FlowControlError),
            14 => Ok(Self::PlugError),
            15 => Ok(Self::LockedAdapter),
            32 => Ok(Self::DisplayPortBandwidth),
            33 => Ok(Self::RouterOperationComplete),
            34 => Ok(Self::PortOperationComplete),
            35 => Ok(Self::PcieWake),
            36 => Ok(Self::DisplayPortConnection),
            37 => Ok(Self::DisplayPortDiscovery),
            38 => Ok(Self::LinkRecovery),
            39 => Ok(Self::AsymmetricLink),
            _ => Err(EventError::UnsupportedCode(value)),
        }
    }
}

/// Actual notification capability configuration, not merely advertised support.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotificationMode {
    /// Sequence capability is unsupported or disabled; notifications must have Sq=0.
    #[default]
    Legacy,
    /// A completed Set Capabilities operation enabled the Sequence bit.
    Sequenced,
}

/// Router-originated event content, independent of its control-packet envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EventKind {
    /// Defined Table 6-12 event; interpretation/response policy is not fabricated.
    Notification {
        /// Event Code identifying the specific router or adapter event.
        code: EventCode,
        /// Six-bit Event Info with code-specific semantics.
        info: u8,
    },
    /// A reported Adapter hot-plug or hot-unplug, not an enumerated child router.
    HotPlug {
        /// The reporting router's Adapter Number, which may be Lane 1.
        adapter: AdapterNumber,
        /// True for UPG=1 (hot-unplug), false for hot-plug.
        unplug: bool,
    },
}

/// Integrity-checked, representable router event with no fabricated request sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouterEvent {
    route: TopologyId,
    kind: EventKind,
    sequence: bool,
}
impl RouterEvent {
    /// Constructs a router Notification Packet, not a manager HP_ACK.
    ///
    /// # Errors
    /// Rejects Event Info wider than six bits, nonzero reserved Info for domain/wake
    /// errors, and reserved Router Operation completion values.
    pub fn notification(
        route: TopologyId,
        code: EventCode,
        info: u8,
        sequence: bool,
    ) -> Result<Self, EventError> {
        if info > 63
            || (matches!(
                code,
                EventCode::EnumeratedDomainError
                    | EventCode::UnenumeratedDomainError
                    | EventCode::PcieWake
            ) && info != 0)
            || (code == EventCode::RouterOperationComplete && info > 3)
        {
            return Err(EventError::Info);
        }
        Ok(Self {
            route,
            kind: EventKind::Notification { code, info },
            sequence,
        })
    }
    /// Constructs a Table 6-9 Hot Plug Event Packet from an observed Adapter event.
    #[must_use]
    pub const fn hotplug(route: TopologyId, adapter: AdapterNumber, unplug: bool) -> Self {
        Self {
            route,
            kind: EventKind::HotPlug { adapter, unplug },
            sequence: false,
        }
    }
    /// Originating router, not a child inferred from Event Info.
    #[must_use]
    pub const fn route(self) -> TopologyId {
        self.route
    }
    /// Interpreted event fields.
    #[must_use]
    pub const fn kind(self) -> EventKind {
        self.kind
    }
    /// Notification Sq; always false for the unsequenced Hot Plug packet format.
    #[must_use]
    pub const fn sequence(self) -> bool {
        self.sequence
    }
    /// Exact PDF 3 or PDF 5 Control Packet, with CM=1, HEC and CRC32C.
    #[must_use]
    pub fn dwords(self) -> Vec<u32> {
        let (pdf, word) = match self.kind {
            EventKind::Notification { code, info } => (
                3,
                u32::from(code.raw()) | (u32::from(info) << 8) | (u32::from(self.sequence) << 14),
            ),
            EventKind::HotPlug { adapter, unplug } => {
                (5, u32::from(adapter.get()) | (u32::from(unplug) << 31))
            }
        };
        encode_control(pdf, self.route, true, &[word])
    }
    /// Validates HEC, CRC32C, direction and event fields before producing an event.
    /// Reserved fields are ignored after integrity validation.
    ///
    /// # Errors
    /// Rejects malformed control packets, unsupported PDFs/codes, manager HP_ACK,
    /// reserved PG values, and invalid Event Info or Adapter Numbers.
    pub fn decode(words: &[u32]) -> Result<Self, EventError> {
        let packet = decode_control(words)?;
        if !packet.upstream {
            return Err(EventError::Direction);
        }
        let [word] = packet.data else {
            return Err(EventError::Shape);
        };
        match packet.pdf {
            3 => {
                if word >> 30 != 0 {
                    return Err(EventError::Shape);
                }
                Self::notification(
                    packet.route,
                    EventCode::decode(word.to_le_bytes()[0])?,
                    ((word >> 8) & 63) as u8,
                    word & (1 << 14) != 0,
                )
            }
            5 => Ok(Self::hotplug(
                packet.route,
                AdapterNumber::new((word & 63) as u8)?,
                word >> 31 != 0,
            )),
            _ => Err(EventError::Shape),
        }
    }
    fn acknowledgement(self, mode: NotificationMode) -> Result<Option<Vec<u32>>, EventError> {
        match self.kind {
            EventKind::Notification { code, .. } => {
                if mode == NotificationMode::Legacy && self.sequence {
                    return Err(EventError::Sequence);
                }
                if !code.requires_acknowledgement() {
                    return Ok(None);
                }
                Ok(Some(match mode {
                    NotificationMode::Legacy => encode_control(4, self.route, false, &[]),
                    NotificationMode::Sequenced => {
                        encode_control(8, self.route, false, &[u32::from(self.sequence)])
                    }
                }))
            }
            EventKind::HotPlug { adapter, unplug } => {
                let pg = if unplug { 3 } else { 2 };
                Ok(Some(encode_control(
                    3,
                    self.route,
                    false,
                    &[7 | (u32::from(adapter.get()) << 8) | (pg << 30)],
                )))
            }
        }
    }
}

/// A received event plus the exact response that must be sent in receive order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventReceipt {
    event: RouterEvent,
    duplicate: bool,
    acknowledgement: Option<Vec<u32>>,
}
impl EventReceipt {
    /// The validated event; a duplicate must not repeat policy side effects.
    #[must_use]
    pub const fn event(&self) -> RouterEvent {
        self.event
    }
    /// True only when the packet has a reliable retransmission identity.
    #[must_use]
    pub const fn duplicate(&self) -> bool {
        self.duplicate
    }
    /// Borrowed acknowledgement DWs to submit to the real Control Packet transport.
    /// Acknowledgement does not assert that event-specific recovery has completed.
    #[must_use]
    pub fn acknowledgement(&self) -> Option<&[u32]> {
        self.acknowledgement.as_deref()
    }
}

/// Invalid or unsupported event; no event policy or duplicate state is applied.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EventError {
    /// Control integrity, topology, time or configuration-management error.
    #[error("event control packet: {0}")]
    Control(#[from] ConfigError),
    /// An event contains a reserved code or a manager-only HP_ACK code.
    #[error("unsupported router event code {0}")]
    UnsupportedCode(u8),
    /// PDF, payload size or PG is not a router event supported by this receiver.
    #[error("invalid event packet shape")]
    Shape,
    /// The Control Packet targets a router instead of the Connection Manager.
    #[error("event must have CM set")]
    Direction,
    /// Event Info contains a reserved value for this event code.
    #[error("invalid event info")]
    Info,
    /// Invalid Hot Plug Adapter Number.
    #[error("hot plug adapter: {0}")]
    Adapter(#[from] Usb4Error),
    /// Legacy Sq=1, conflicting retransmission identity, or non-ACK Sq changed.
    #[error("inconsistent notification sequence")]
    Sequence,
}

#[derive(Debug)]
pub(super) struct RouterEvents {
    mode: NotificationMode,
    last: Option<RouterEvent>,
    plugs: [Option<bool>; 64],
}
impl Default for RouterEvents {
    fn default() -> Self {
        Self {
            mode: NotificationMode::default(),
            last: None,
            plugs: [None; 64],
        }
    }
}
impl RouterEvents {
    pub(super) fn observe_mode(&mut self, mode: NotificationMode) {
        if self.mode != mode {
            self.last = None;
        }
        self.mode = mode;
    }
    pub(super) fn receive(&mut self, event: RouterEvent) -> Result<EventReceipt, EventError> {
        let acknowledgement = event.acknowledgement(self.mode)?;
        let duplicate = match event.kind {
            EventKind::Notification { code, .. }
                if code.requires_acknowledgement() && self.mode == NotificationMode::Sequenced =>
            {
                let repeated = self
                    .last
                    .is_some_and(|last| last.sequence == event.sequence);
                if repeated && self.last != Some(event) {
                    return Err(EventError::Sequence);
                }
                self.last = Some(event);
                repeated
            }
            EventKind::Notification { .. }
                if self.mode == NotificationMode::Sequenced
                    && self
                        .last
                        .is_some_and(|last| last.sequence != event.sequence) =>
            {
                return Err(EventError::Sequence);
            }
            EventKind::HotPlug { adapter, unplug } => {
                let prior = &mut self.plugs[usize::from(adapter.get())];
                let repeated = *prior == Some(unplug);
                *prior = Some(unplug);
                repeated
            }
            _ => false,
        };
        Ok(EventReceipt {
            event,
            duplicate,
            acknowledgement,
        })
    }
}
