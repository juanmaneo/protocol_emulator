// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Bounded USB4 Configuration Layer requests/responses (v2.0 November 2025,
//! §§6.2, 6.4.2.3–6.4.2.6, 6.4.4). Topology is populated from real observed
//! downstream connections, not invented enumeration results. One request may be
//! outstanding. The optional retry policy uses the recommended 10ms domain timeout.
//! Router notifications are validated and acknowledged through [`super::notifications`].
//! Router operations, PD discovery and register side effects still require the actual
//! router/backend, not a generic fabricated register array.
use super::host_frame::crc32c;
use super::notifications::{EventError, EventReceipt, NotificationMode, RouterEvent, RouterEvents};
use super::{Usb4Error, correct_header, header_hec};
use std::{collections::HashMap, rc::Rc, time::Duration};

/// A valid domain route, zero to five six-bit downstream Lane-0 adapter numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TopologyId(u64);
impl TopologyId {
    /// Root has an empty route; each child uses the next least-significant byte.
    ///
    /// # Errors
    /// Rejects depth above five, zero adapter numbers, and numbers above 63.
    pub fn new(adapters: &[u8]) -> Result<Self, ConfigError> {
        if adapters.len() > 5 || adapters.iter().any(|n| *n == 0 || *n > 63) {
            return Err(ConfigError::Topology);
        }
        Ok(Self(
            adapters
                .iter()
                .enumerate()
                .fold(0, |route, (level, adapter)| {
                    route | (u64::from(*adapter) << (level * 8))
                }),
        ))
    }
    /// Returns the route without the response CM bit.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
    fn descendant_of(self, parent: Self) -> bool {
        let bytes = parent.0.to_le_bytes();
        bytes
            .iter()
            .zip(self.0.to_le_bytes())
            .take_while(|(a, _)| **a != 0)
            .all(|(a, b)| *a == b)
    }
    fn child(self, adapter: u8) -> Result<Self, ConfigError> {
        let mut route: Vec<_> = self
            .0
            .to_le_bytes()
            .into_iter()
            .take_while(|n| *n != 0)
            .collect();
        route.push(adapter);
        Self::new(&route)
    }
}

/// Table 6-2 configuration-space selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigSpace {
    /// Per-ingress Path Configuration Space.
    Path,
    /// Adapter Configuration Space.
    Adapter,
    /// Router Configuration Space, addressed through adapter zero in requests.
    Router,
    /// Counters Configuration Space.
    Counters,
}

/// A checked 13-bit DW address, six-bit adapter and 0..=60-DW operation size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigTarget {
    space: ConfigSpace,
    adapter: u8,
    address: u16,
    count: u8,
}
impl ConfigTarget {
    /// Zero-sized requests are representable: §6.4.3.3 defines their handling.
    ///
    /// # Errors
    /// Returns `Target` for out-of-range fields. Router requests additionally require
    /// adapter zero, checked when constructing the request packet.
    pub const fn new(
        space: ConfigSpace,
        adapter: u8,
        address: u16,
        count: u8,
    ) -> Result<Self, ConfigError> {
        if adapter > 63 || address > 8191 || count > 60 {
            return Err(ConfigError::Target);
        }
        Ok(Self {
            space,
            adapter,
            address,
            count,
        })
    }
    /// Returns the first configuration DW address.
    #[must_use]
    pub const fn address(self) -> u16 {
        self.address
    }
    /// Returns the requested DW count.
    #[must_use]
    pub const fn count(self) -> u8 {
        self.count
    }
    // DiscoveryTarget bounds space/adapter; ReadStep bounds address and count before use.
    pub(super) const fn discovery_registers(
        space: ConfigSpace,
        adapter: u8,
        address: u16,
        count: u8,
    ) -> Self {
        Self {
            space,
            adapter,
            address,
            count,
        }
    }
    pub(super) const fn path_registers(adapter: u8, address: u16, count: u8) -> Self {
        Self {
            space: ConfigSpace::Path,
            adapter,
            address,
            count,
        }
    }
    fn word(self, sequence: u8) -> u32 {
        let selector = match self.space {
            ConfigSpace::Path => 0,
            ConfigSpace::Adapter => 1,
            ConfigSpace::Router => 2,
            ConfigSpace::Counters => 3,
        };
        u32::from(self.address)
            | (u32::from(self.count) << 13)
            | (u32::from(self.adapter) << 19)
            | (selector << 25)
            | (u32::from(sequence) << 27)
    }
}

/// Read/write request and response types; the route CM bit distinguishes direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigKind {
    /// Manager-to-router read, PDF 1 and CM clear.
    ReadRequest,
    /// Router-to-manager read data, PDF 1 and CM set.
    ReadResponse,
    /// Manager-to-router write data, PDF 2 and CM clear.
    WriteRequest,
    /// Router-to-manager write completion, PDF 2 and CM set.
    WriteResponse,
}
impl ConfigKind {
    const fn response(self) -> bool {
        matches!(self, Self::ReadResponse | Self::WriteResponse)
    }
    const fn carries_data(self) -> bool {
        matches!(self, Self::ReadResponse | Self::WriteRequest)
    }
    const fn pdf(self) -> u32 {
        if matches!(self, Self::ReadRequest | Self::ReadResponse) {
            1
        } else {
            2
        }
    }
}

/// Configuration transaction/format failure. Corrupt or mismatched responses never retire requests.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigError {
    /// Route depth or an adapter number is invalid.
    #[error("invalid topology route")]
    Topology,
    /// The observation duplicates a child or exceeds 64 routers.
    #[error("topology table full or child already registered")]
    TopologyFull,
    /// No connection observation established this router.
    #[error("router is not in the observed topology")]
    UnknownRouter,
    /// Configuration space, adapter or range fields are invalid.
    #[error("invalid configuration target")]
    Target,
    /// Packet kind, size or data count is inconsistent.
    #[error("invalid configuration packet shape")]
    Shape,
    /// Transaction sequence exceeds two bits.
    #[error("invalid sequence number")]
    Sequence,
    /// Transport header failed HEC validation/correction.
    #[error("configuration header: {0}")]
    Header(#[from] Usb4Error),
    /// Control payload failed end-to-end integrity validation.
    #[error("control packet CRC32C failed")]
    Crc,
    /// The domain's one outstanding transaction has not retired.
    #[error("one configuration request is already outstanding")]
    Busy,
    /// A remote path entry belongs to a different scheduler, or its lease was lost.
    #[error("path entry is reserved or does not belong to this scheduler")]
    PathInUse,
    /// Router operations or adapter lifecycle registers belong to another owner.
    #[error("router or adapter control registers are reserved")]
    ControlInUse,
    /// A response arrived without a pending transaction.
    #[error("no request is outstanding")]
    NoRequest,
    /// Response route, range, kind or sequence is not the pending request's.
    #[error("response does not match outstanding request")]
    Mismatch,
    /// Timestamp precedes the last accepted manager event.
    #[error("configuration clock moved backwards")]
    Time,
    /// All three dispatched attempts passed their ten-millisecond deadline.
    #[error("configuration request timed out after three attempts")]
    Timeout,
}

/// Exact Control Packet DW representation, including route and CRC but not PHY symbols.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigPacket {
    /// Request/response direction and read/write operation.
    kind: ConfigKind,
    /// Target router or originating router for a response.
    route: TopologyId,
    /// Requested register range (response echoes this range).
    target: ConfigTarget,
    /// Two-bit transaction sequence, preserved on retries.
    sequence: u8,
    data: Vec<u32>,
}
impl ConfigPacket {
    /// Constructs a packet; write requests and read responses carry exactly `count` DWs.
    ///
    /// # Errors
    /// Returns `Shape`, `Sequence` or `Target` for invalid direction/data/field combinations.
    pub fn new(
        kind: ConfigKind,
        route: TopologyId,
        target: ConfigTarget,
        sequence: u8,
        data: &[u32],
    ) -> Result<Self, ConfigError> {
        if sequence > 3 {
            return Err(ConfigError::Sequence);
        }
        let expected = if kind.carries_data() {
            usize::from(target.count)
        } else {
            0
        };
        if data.len() != expected {
            return Err(ConfigError::Shape);
        }
        if !kind.response() && target.space == ConfigSpace::Router && target.adapter != 0 {
            return Err(ConfigError::Target);
        }
        Ok(Self {
            kind,
            route,
            target,
            sequence,
            data: data.to_vec(),
        })
    }
    /// Returns the packet operation and direction.
    #[must_use]
    pub const fn kind(&self) -> ConfigKind {
        self.kind
    }
    /// Returns the target/origin route.
    #[must_use]
    pub const fn route(&self) -> TopologyId {
        self.route
    }
    /// Returns the checked configuration range.
    #[must_use]
    pub const fn target(&self) -> ConfigTarget {
        self.target
    }
    /// Returns the two-bit transaction sequence.
    #[must_use]
    pub const fn sequence(&self) -> u8 {
        self.sequence
    }
    /// Borrows write data or returned read data, in increasing register address order.
    #[must_use]
    pub fn data(&self) -> &[u32] {
        &self.data
    }
    /// Encodes HEC and CRC32C, including zero-as-256 transport length.
    #[must_use]
    pub fn dwords(&self) -> Vec<u32> {
        let mut data = vec![self.target.word(self.sequence)];
        data.extend_from_slice(&self.data);
        encode_control(self.kind.pdf(), self.route, self.kind.response(), &data)
    }
    /// Corrects header HEC and validates the complete control payload's CRC32C.
    /// Reserved bits are ignored only after CRC validation.
    ///
    /// # Errors
    /// Returns header, shape, route, target or CRC errors without producing partial data.
    pub fn decode(words: &[u32]) -> Result<Self, ConfigError> {
        let control = decode_control(words)?;
        let (&descriptor, data) = control.data.split_first().ok_or(ConfigError::Shape)?;
        let kind = match (control.pdf, control.upstream) {
            (1, false) => ConfigKind::ReadRequest,
            (1, true) => ConfigKind::ReadResponse,
            (2, false) => ConfigKind::WriteRequest,
            (2, true) => ConfigKind::WriteResponse,
            _ => return Err(ConfigError::Shape),
        };
        let space = match (descriptor >> 25) & 3 {
            0 => ConfigSpace::Path,
            1 => ConfigSpace::Adapter,
            2 => ConfigSpace::Router,
            _ => ConfigSpace::Counters,
        };
        let target = ConfigTarget::new(
            space,
            ((descriptor >> 19) & 63) as u8,
            (descriptor & 8191) as u16,
            ((descriptor >> 13) & 63) as u8,
        )?;
        Self::new(
            kind,
            control.route,
            target,
            ((descriptor >> 27) & 3) as u8,
            data,
        )
    }
}

pub(super) struct ControlPacket<'a> {
    pub pdf: u32,
    pub route: TopologyId,
    pub upstream: bool,
    pub data: &'a [u32],
}

// Callers supply validated payloads of at most 61 DWs, with a defined four-bit PDF.
pub(super) fn encode_control(
    pdf: u32,
    route: TopologyId,
    upstream: bool,
    data: &[u32],
) -> Vec<u32> {
    let length = (data.len() + 3) * 4;
    let fields = (pdf << 28) | (u32::from(length.to_le_bytes()[0]) << 8);
    let route_bytes = route.0.to_be_bytes();
    let high = u32::from_be_bytes([
        route_bytes[0],
        route_bytes[1],
        route_bytes[2],
        route_bytes[3],
    ]) | (u32::from(upstream) << 31);
    let low = u32::from_be_bytes([
        route_bytes[4],
        route_bytes[5],
        route_bytes[6],
        route_bytes[7],
    ]);
    let mut output = vec![fields | u32::from(header_hec(fields)), high, low];
    output.extend_from_slice(data);
    let bytes: Vec<_> = output[1..].iter().flat_map(|n| n.to_be_bytes()).collect();
    output.push(crc32c(&bytes));
    output
}

pub(super) fn decode_control(words: &[u32]) -> Result<ControlPacket<'_>, ConfigError> {
    if !(4..=65).contains(&words.len()) {
        return Err(ConfigError::Shape);
    }
    let header = correct_header(words[0])?;
    let length = if header.to_be_bytes()[2] == 0 {
        256
    } else {
        usize::from(header.to_be_bytes()[2])
    };
    if length != (words.len() - 1) * 4 || header & 0x087f_0000 != 0 {
        return Err(ConfigError::Shape);
    }
    let bytes: Vec<_> = words[1..words.len() - 1]
        .iter()
        .flat_map(|n| n.to_be_bytes())
        .collect();
    if crc32c(&bytes) != words[words.len() - 1] {
        return Err(ConfigError::Crc);
    }

    let raw = (u64::from(words[1] & 0x00ff_ffff) << 32) | u64::from(words[2]);
    let route_bytes = raw.to_le_bytes();
    let route_len = route_bytes
        .iter()
        .rposition(|n| n & 63 != 0)
        .map_or(0, |i| i + 1);
    let adapters: Vec<_> = route_bytes[..route_len].iter().map(|n| n & 63).collect();
    let route = TopologyId::new(&adapters)?;
    Ok(ControlPacket {
        pdf: header >> 28,
        route,
        upstream: words[1] & 0x8000_0000 != 0,
        data: &words[3..words.len() - 1],
    })
}

#[derive(Clone, Debug)]
pub(super) struct ConfigTicket(Rc<()>);

impl ConfigTicket {
    pub(super) fn new() -> Self {
        Self(Rc::new(()))
    }
}

#[derive(Debug)]
struct Pending {
    ticket: ConfigTicket,
    request: ConfigPacket,
    sent: Duration,
    attempts: u8,
}

/// Domain-scoped connection-manager transaction engine, bounded to 64 observed routers.
#[derive(Debug)]
pub struct ConfigManager {
    routers: HashMap<TopologyId, ConfigTicket>,
    paths: HashMap<(TopologyId, u8, u16), ConfigTicket>,
    controls: HashMap<(TopologyId, u8), ConfigTicket>,
    outputs: HashMap<(TopologyId, u8, u8), ConfigTicket>,
    events: HashMap<TopologyId, RouterEvents>,
    pending: Option<Pending>,
    sequence: u8,
    now: Duration,
}
impl ConfigManager {
    /// Registers only the host router. No downstream presence is assumed.
    #[must_use]
    pub fn new() -> Self {
        Self {
            routers: HashMap::from([(TopologyId(0), ConfigTicket::new())]),
            paths: HashMap::new(),
            controls: HashMap::new(),
            outputs: HashMap::new(),
            events: HashMap::from([(TopologyId(0), RouterEvents::default())]),
            pending: None,
            sequence: 0,
            now: Duration::ZERO,
        }
    }
    /// Records an actual connected child of an already observed parent.
    ///
    /// # Errors
    /// Returns topology errors or `UnknownRouter`; bounded table updates are atomic.
    pub fn connected(
        &mut self,
        parent: TopologyId,
        adapter: u8,
    ) -> Result<TopologyId, ConfigError> {
        if !self.routers.contains_key(&parent) {
            return Err(ConfigError::UnknownRouter);
        }
        let child = parent.child(adapter)?;
        if self.routers.len() == 64 || self.routers.contains_key(&child) {
            return Err(ConfigError::TopologyFull);
        }
        self.routers.insert(child, ConfigTicket::new());
        self.events.insert(child, RouterEvents::default());
        Ok(child)
    }
    /// Removes an unplugged subtree and cancels an outstanding transaction targeting it.
    /// Returns whether a transaction was cancelled; the root itself cannot be unplugged.
    ///
    /// # Errors
    /// Returns `UnknownRouter` or `Topology` without modifying the table.
    pub fn disconnected(&mut self, route: TopologyId) -> Result<bool, ConfigError> {
        if route.0 == 0 {
            return Err(ConfigError::Topology);
        }
        if !self.routers.contains_key(&route) {
            return Err(ConfigError::UnknownRouter);
        }
        self.routers
            .retain(|candidate, _| !candidate.descendant_of(route));
        self.paths
            .retain(|(candidate, _, _), _| !candidate.descendant_of(route));
        self.events
            .retain(|candidate, _| !candidate.descendant_of(route));
        self.controls
            .retain(|(candidate, _), _| !candidate.descendant_of(route));
        self.outputs
            .retain(|(candidate, _, _), _| !candidate.descendant_of(route));
        let cancelled = self
            .pending
            .as_ref()
            .is_some_and(|p| p.request.route.descendant_of(route));
        if cancelled {
            self.pending = None;
        }
        Ok(cancelled)
    }
    /// Records a notification Sequence capability change after the real Set Capabilities
    /// operation completed. This does not send that operation or infer support.
    ///
    /// # Errors
    /// Returns `Time` or `UnknownRouter` without changing notification state. Recording
    /// the same mode is idempotent; it cannot reset duplicate detection.
    pub fn notification_mode_observed(
        &mut self,
        now: Duration,
        route: TopologyId,
        mode: NotificationMode,
    ) -> Result<(), ConfigError> {
        if now < self.now {
            return Err(ConfigError::Time);
        }
        let events = self
            .events
            .get_mut(&route)
            .ok_or(ConfigError::UnknownRouter)?;
        events.observe_mode(mode);
        self.now = now;
        Ok(())
    }

    // Called only after this manager accepted the operation's matching response.
    pub(super) fn confirmed_notification_mode(
        &mut self,
        route: TopologyId,
        mode: NotificationMode,
    ) {
        self.events.entry(route).or_default().observe_mode(mode);
    }

    /// Processes one router Notification or Hot Plug Event in transport receive order.
    /// Submit returned acknowledgement DWs to the actual transport, including duplicates.
    /// Error events are not guessed to refer to the current configuration request: no
    /// request SN exists in their wire format. The request remains pending for policy.
    ///
    /// # Errors
    /// Returns typed integrity, event, time, unknown-router or sequence errors without
    /// changing event state or outstanding requests. Legacy events are never deduplicated
    /// solely by contents. Hot Plug events do not automatically enumerate or remove routers.
    pub fn receive_event(
        &mut self,
        now: Duration,
        words: &[u32],
    ) -> Result<EventReceipt, EventError> {
        if now < self.now {
            return Err(ConfigError::Time.into());
        }
        let event = RouterEvent::decode(words)?;
        let events = self
            .events
            .get_mut(&event.route())
            .ok_or(ConfigError::UnknownRouter)?;
        let receipt = events.receive(event)?;
        self.now = now;
        Ok(receipt)
    }

    /// Sends one actual Read/Write Request. `now` is its PHY dispatch timestamp.
    ///
    /// # Errors
    /// Returns `Busy`, `Time`, `UnknownRouter` or packet-validation errors, atomically.
    pub fn request(
        &mut self,
        now: Duration,
        kind: ConfigKind,
        route: TopologyId,
        target: ConfigTarget,
        data: &[u32],
    ) -> Result<Vec<u32>, ConfigError> {
        if kind == ConfigKind::WriteRequest
            && self
                .controls
                .contains_key(&Self::control_key(route, target))
        {
            return Err(ConfigError::ControlInUse);
        }
        if kind == ConfigKind::WriteRequest
            && target.space == ConfigSpace::Path
            && data.iter().enumerate().any(|(offset, word)| {
                (usize::from(target.address) + offset) % 2 == 0
                    && word & (1 << 31) != 0
                    && self.outputs.contains_key(&(
                        route,
                        ((word >> 11) & 63) as u8,
                        (word & 127) as u8,
                    ))
            })
        {
            return Err(ConfigError::PathInUse);
        }
        if kind == ConfigKind::WriteRequest
            && target.space == ConfigSpace::Path
            && target.count != 0
            && self.paths.keys().any(|(router, adapter, base)| {
                *router == route
                    && *adapter == target.adapter
                    && target.address < base + 2
                    && target.address + u16::from(target.count) > *base
            })
        {
            return Err(ConfigError::PathInUse);
        }
        self.request_tracked(now, kind, route, target, data)
            .map(|(words, _)| words)
    }

    fn control_key(route: TopologyId, target: ConfigTarget) -> (TopologyId, u8) {
        (
            route,
            if target.space == ConfigSpace::Router {
                0
            } else {
                target.adapter
            },
        )
    }

    pub(super) fn request_owned(
        &mut self,
        now: Duration,
        route: TopologyId,
        target: ConfigTarget,
        data: Option<&[u32]>,
        owner: &ConfigTicket,
    ) -> Result<(Vec<u32>, ConfigTicket), ConfigError> {
        let key = Self::control_key(route, target);
        if self
            .controls
            .get(&key)
            .is_some_and(|held| !Rc::ptr_eq(&held.0, &owner.0))
        {
            return Err(ConfigError::ControlInUse);
        }
        let kind = if data.is_some() {
            ConfigKind::WriteRequest
        } else {
            ConfigKind::ReadRequest
        };
        let request = self.request_tracked(now, kind, route, target, data.unwrap_or(&[]))?;
        self.controls.insert(key, owner.clone());
        Ok(request)
    }

    pub(super) fn check_control(
        &self,
        route: TopologyId,
        target: ConfigTarget,
        owner: &ConfigTicket,
        lease: &ConfigTicket,
    ) -> Result<(), ConfigError> {
        let actual = self.routers.get(&route).ok_or(ConfigError::UnknownRouter)?;
        if Rc::ptr_eq(&actual.0, &lease.0)
            && self
                .controls
                .get(&Self::control_key(route, target))
                .is_some_and(|held| Rc::ptr_eq(&held.0, &owner.0))
        {
            Ok(())
        } else {
            Err(ConfigError::Mismatch)
        }
    }

    pub(super) fn release_control(&mut self, owner: &ConfigTicket) {
        self.controls
            .retain(|_, held| !Rc::ptr_eq(&held.0, &owner.0));
    }

    pub(super) fn request_tracked(
        &mut self,
        now: Duration,
        kind: ConfigKind,
        route: TopologyId,
        target: ConfigTarget,
        data: &[u32],
    ) -> Result<(Vec<u32>, ConfigTicket), ConfigError> {
        if now < self.now {
            return Err(ConfigError::Time);
        }
        if self.pending.is_some() {
            return Err(ConfigError::Busy);
        }
        if !self.routers.contains_key(&route) {
            return Err(ConfigError::UnknownRouter);
        }
        if kind.response() {
            return Err(ConfigError::Shape);
        }
        let packet = ConfigPacket::new(kind, route, target, self.sequence, data)?;
        let words = packet.dwords();
        let ticket = ConfigTicket::new();
        self.pending = Some(Pending {
            ticket: ticket.clone(),
            request: packet,
            sent: now,
            attempts: 1,
        });
        self.sequence = (self.sequence + 1) & 3;
        self.now = now;
        Ok((words, ticket))
    }

    pub(super) fn install_path(
        &mut self,
        now: Duration,
        route: TopologyId,
        target: ConfigTarget,
        data: &[u32],
        owner: &ConfigTicket,
    ) -> Result<(Vec<u32>, ConfigTicket), ConfigError> {
        if self
            .controls
            .get(&Self::control_key(route, target))
            .is_some_and(|held| !Rc::ptr_eq(&held.0, &owner.0))
        {
            return Err(ConfigError::ControlInUse);
        }
        let key = (route, target.adapter, target.address);
        let output = (route, ((data[0] >> 11) & 63) as u8, (data[0] & 127) as u8);
        if self.paths.contains_key(&key) || self.outputs.contains_key(&output) {
            return Err(ConfigError::PathInUse);
        }
        let request = self.request_tracked(now, ConfigKind::WriteRequest, route, target, data)?;
        self.paths.insert(key, owner.clone());
        self.outputs.insert(output, owner.clone());
        Ok(request)
    }

    pub(super) fn check_path(
        &self,
        route: TopologyId,
        target: ConfigTarget,
        owner: &ConfigTicket,
    ) -> Result<(), ConfigError> {
        match self.paths.get(&(route, target.adapter, target.address)) {
            Some(lease) if Rc::ptr_eq(&lease.0, &owner.0) => Ok(()),
            _ => Err(ConfigError::PathInUse),
        }
    }

    // Callers validate the reservation before completing the drain. The same owner
    // releases its ingress and egress allocation; no second optional lookup is needed.
    pub(super) fn release_path(
        &mut self,
        route: TopologyId,
        target: ConfigTarget,
        owner: &ConfigTicket,
    ) {
        self.paths.remove(&(route, target.adapter, target.address));
        self.outputs
            .retain(|_, held| !Rc::ptr_eq(&held.0, &owner.0));
    }

    pub(super) fn router_lease(&self, route: TopologyId) -> Result<ConfigTicket, ConfigError> {
        self.routers
            .get(&route)
            .cloned()
            .ok_or(ConfigError::UnknownRouter)
    }

    pub(super) fn check_router_lease(
        &self,
        route: TopologyId,
        lease: &ConfigTicket,
    ) -> Result<(), ConfigError> {
        let actual = self.routers.get(&route).ok_or(ConfigError::UnknownRouter)?;
        if Rc::ptr_eq(&actual.0, &lease.0) {
            Ok(())
        } else {
            Err(ConfigError::Mismatch)
        }
    }

    // A software lease prevents a path's retry loop from sending someone else's request,
    // even when the two-bit wire SN and identical register ranges eventually recur.
    pub(super) fn check_ticket(&self, ticket: &ConfigTicket) -> Result<(), ConfigError> {
        let pending = self.pending.as_ref().ok_or(ConfigError::NoRequest)?;
        if Rc::ptr_eq(&pending.ticket.0, &ticket.0) {
            Ok(())
        } else {
            Err(ConfigError::Mismatch)
        }
    }

    /// Receives a CRC-checked response. Router-space Read Responses may identify the
    /// real ingress adapter rather than echoing adapter zero (Table 6-3).
    ///
    /// # Errors
    /// Malformed or mismatched responses leave the outstanding request intact.
    /// The caller must service `poll` deadlines; after timeout, a response has no request.
    pub fn response(&mut self, now: Duration, words: &[u32]) -> Result<ConfigPacket, ConfigError> {
        if now < self.now {
            return Err(ConfigError::Time);
        }
        let response = ConfigPacket::decode(words)?;
        let pending = self.pending.as_ref().ok_or(ConfigError::NoRequest)?;
        let request = &pending.request;
        let mut expected = request.target;
        if request.kind == ConfigKind::ReadRequest && expected.space == ConfigSpace::Router {
            expected.adapter = response.target.adapter;
        }
        if !response.kind.response()
            || response.kind.pdf() != request.kind.pdf()
            || response.route != request.route
            || response.target != expected
            || response.sequence != request.sequence
        {
            return Err(ConfigError::Mismatch);
        }
        self.pending = None;
        self.now = now;
        Ok(response)
    }
    /// Stops retrying an outstanding request after an explicit policy decision.
    /// Returns the request so policy can record its possibly partial remote effects.
    /// This is not a remote rollback: path reservations remain held and later responses
    /// cannot complete the cancelled transaction. In particular, an Address Error can
    /// describe a write that already modified the in-range registers (§6.4.3.3).
    ///
    /// # Errors
    /// Returns `Time` without cancelling anything if the timestamp moved backwards.
    pub fn cancel_request(&mut self, now: Duration) -> Result<Option<ConfigPacket>, ConfigError> {
        if now < self.now {
            return Err(ConfigError::Time);
        }
        self.now = now;
        Ok(self.pending.take().map(|pending| pending.request))
    }

    /// Retries the identical request every 10ms, at most three total attempts.
    ///
    /// # Errors
    /// Returns `Timeout` and retires the failed request after its third full interval,
    /// or `Time` for a backwards timestamp. No hidden background timer runs.
    pub fn poll(&mut self, now: Duration) -> Result<Option<Vec<u32>>, ConfigError> {
        if now < self.now {
            return Err(ConfigError::Time);
        }
        self.now = now;
        let Some(pending) = &mut self.pending else {
            return Ok(None);
        };
        if now - pending.sent < Duration::from_millis(10) {
            return Ok(None);
        }
        if pending.attempts == 3 {
            self.pending = None;
            return Err(ConfigError::Timeout);
        }
        pending.attempts += 1;
        pending.sent = now;
        Ok(Some(pending.request.dwords()))
    }
}
impl Default for ConfigManager {
    fn default() -> Self {
        Self::new()
    }
}
