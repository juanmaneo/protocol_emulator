// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Real remote Lane Path lifecycle using Control Packets, USB4 v2.0 November 2025
//! §§5.4, 6.4.3.3, 8.2.3.4, Tables 8-22–8-23. This drives the shared ConfigManager, rather than
//! assuming a write completed. Teardown polls the actual Pending Packets bit and
//! waits >=2us after observing it clear before permitting HopID reuse.
//!
//! Use one ConfigManager per domain. Dispatch returned Control Packet DWs to the
//! real transport and pass matching replies to `LanePath::response`; service `poll`
//! even without traffic. Entry reservations prevent another path or raw write from
//! bypassing drain. A timeout retains the reservation because remote state is unknown;
//! physical removal/rediscovery invalidates it, not a guessed successful teardown.
//! Callers must check router capabilities and reserve the matching egress resources
//! before setup. This does not enable a USB3/PCIe/DisplayPort protocol adapter.
use super::configuration::{
    ConfigError, ConfigKind, ConfigManager, ConfigTarget, ConfigTicket, TopologyId,
};
use super::{AdapterNumber, HopId};
use std::time::Duration;

/// Validated dedicated-buffer Lane Path configuration (IFC=EFC=1, ISE=ESE=0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LanePathConfig {
    words: [u32; 2],
}
impl LanePathConfig {
    /// Builds Table 8-22 registers. Credits are maximum-packet slots, not bytes.
    ///
    /// # Errors
    /// Rejects reserved output HopIDs, zero/128+ credits, weight outside 1..=15,
    /// and priority outside 1..=7. PM support/counters remain disabled.
    pub fn new(
        output: AdapterNumber,
        hop: HopId,
        credits: u8,
        weight: u8,
        priority: u8,
    ) -> Result<Self, PathError> {
        if hop.get() < 8
            || credits == 0
            || credits > 127
            || weight == 0
            || weight > 15
            || priority == 0
            || priority > 7
        {
            return Err(PathError::Configuration);
        }
        Ok(Self {
            words: [
                0x8000_0000
                    | u32::from(hop.get())
                    | (u32::from(output.get()) << 11)
                    | (u32::from(credits) << 17),
                (3 << 24) | u32::from(weight) | (u32::from(priority) << 8),
            ],
        })
    }
    /// Exact PATH_CS_0/PATH_CS_1 words, with reserved/RO fields clear.
    #[must_use]
    pub const fn words(self) -> [u32; 2] {
        self.words
    }
}

/// Path installation and drain phases, observable for the hardware event loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathPhase {
    /// No remote path owned, or teardown and the quiet interval completed.
    Vacant,
    /// Waiting for the setup write's actual response.
    Installing,
    /// Setup succeeded; the remote path is usable.
    Active,
    /// Waiting for the Valid-clear write's actual response.
    Clearing,
    /// Valid is clear; a fresh Pending Packets read is needed.
    Draining,
    /// Waiting for the Pending Packets read response.
    ReadingPending,
    /// Pending Packets was observed clear; the two-microsecond wait is running.
    Quiet,
}

/// Failed path sequencing or configuration transaction.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PathError {
    /// A register field or Lane Adapter HopID is out of range.
    #[error("invalid dedicated Lane Path configuration")]
    Configuration,
    /// Operation would bypass setup or safe teardown ordering.
    #[error("operation is invalid during path phase {0:?}")]
    Phase(PathPhase),
    /// Timestamp precedes a successful path event.
    #[error("path clock moved backwards")]
    Time,
    /// Configuration transport rejected or timed out the operation.
    #[error("configuration transaction: {0}")]
    Transaction(#[from] ConfigError),
}

/// A single remote Lane Path, driven by actual configuration responses.
#[derive(Debug)]
pub struct LanePath {
    route: TopologyId,
    adapter: AdapterNumber,
    hop: HopId,
    registers: [u32; 2],
    ticket: ConfigTicket,
    owner: ConfigTicket,
    phase: PathPhase,
    quiet_since: Duration,
    now: Duration,
}
impl LanePath {
    /// Selects a real router/ingress Lane Adapter/HopID. No writes are performed yet.
    ///
    /// # Errors
    /// Rejects reserved lane HopIDs below eight.
    pub fn new(route: TopologyId, adapter: AdapterNumber, hop: HopId) -> Result<Self, PathError> {
        if hop.get() < 8 {
            return Err(PathError::Configuration);
        }
        Ok(Self {
            route,
            adapter,
            hop,
            registers: [0; 2],
            ticket: ConfigTicket::new(),
            owner: ConfigTicket::new(),
            phase: PathPhase::Vacant,
            quiet_since: Duration::ZERO,
            now: Duration::ZERO,
        })
    }
    /// Returns the last confirmed phase; Active is usable only while its observed router
    /// remains connected. Discard the path on unplug; reconnect creates a new owner.
    #[must_use]
    pub const fn phase(&self) -> PathPhase {
        self.phase
    }
    /// Issues the two-DW setup write. Becomes Active only after its matching response.
    ///
    /// # Errors
    /// Returns phase/time/transaction errors without advancing lifecycle state.
    pub fn install(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        config: LanePathConfig,
    ) -> Result<Vec<u32>, PathError> {
        self.check_time(now)?;
        if self.phase != PathPhase::Vacant {
            return Err(PathError::Phase(self.phase));
        }
        let (words, ticket) = cm.install_path(
            now,
            self.route,
            self.target(0, 2),
            &config.words,
            &self.owner,
        )?;
        self.ticket = ticket;
        self.registers = config.words;
        self.phase = PathPhase::Installing;
        self.now = now;
        Ok(words)
    }
    /// Clears Valid with a paired-DW write, preserving the other configured fields. Earlier consumed packets may finish;
    /// no reuse is permitted before the Pending read and quiet interval complete.
    ///
    /// # Errors
    /// Returns phase/time/transaction errors, retaining Active on a failed request.
    pub fn teardown(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
    ) -> Result<Vec<u32>, PathError> {
        self.check_time(now)?;
        if self.phase != PathPhase::Active {
            return Err(PathError::Phase(self.phase));
        }

        cm.check_path(self.route, self.target(0, 2), &self.owner)?;
        let (words, ticket) = cm.request_tracked(
            now,
            ConfigKind::WriteRequest,
            self.route,
            self.target(0, 2),
            &[self.registers[0] & 0x7fff_ffff, self.registers[1]],
        )?;
        self.ticket = ticket;
        self.phase = PathPhase::Clearing;
        self.now = now;
        Ok(words)
    }
    /// Applies the matching wire response through the manager's route/SN/range checks.
    /// A Pending=1 response schedules another read; Pending=0 starts the quiet interval.
    ///
    /// # Errors
    /// Returns phase/time/transaction errors without accepting malformed responses.
    pub fn response(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        words: &[u32],
    ) -> Result<(), PathError> {
        self.check_time(now)?;
        if !matches!(
            self.phase,
            PathPhase::Installing | PathPhase::Clearing | PathPhase::ReadingPending
        ) {
            return Err(PathError::Phase(self.phase));
        }
        let decoded = super::configuration::ConfigPacket::decode(words)?;
        let (target, kind) = match self.phase {
            PathPhase::Installing => (self.target(0, 2), ConfigKind::WriteResponse),
            PathPhase::Clearing => (self.target(0, 2), ConfigKind::WriteResponse),
            _ => (self.target(0, 2), ConfigKind::ReadResponse),
        };
        if decoded.route() != self.route || decoded.target() != target || decoded.kind() != kind {
            return Err(ConfigError::Mismatch.into());
        }
        cm.check_path(self.route, self.target(0, 2), &self.owner)?;
        cm.check_ticket(&self.ticket)?;
        let response = cm.response(now, words)?;
        self.phase = match self.phase {
            PathPhase::Installing => PathPhase::Active,
            PathPhase::Clearing => PathPhase::Draining,
            _ if response.data()[1] & (1 << 28) != 0 => PathPhase::Draining,
            _ => {
                self.quiet_since = now;
                PathPhase::Quiet
            }
        };
        self.now = now;
        Ok(())
    }
    /// Sends a real Pending Packets read when Draining, drives bounded CM retries
    /// while waiting, and permits reuse after the full 2us quiet interval. There is
    /// no guessed hardware drain-complete callback or synthetic Pending register.
    ///
    /// # Errors
    /// Returns time, lost reservation/transaction or bounded timeout errors. Timeout does
    /// not make the path reusable; its reservation remains held until physical removal.
    pub fn poll(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
    ) -> Result<Option<Vec<u32>>, PathError> {
        self.check_time(now)?;
        if self.phase != PathPhase::Vacant {
            cm.check_path(self.route, self.target(0, 2), &self.owner)?;
        }
        let result = match self.phase {
            PathPhase::Draining => {
                let (words, ticket) = cm.request_tracked(
                    now,
                    ConfigKind::ReadRequest,
                    self.route,
                    self.target(0, 2),
                    &[],
                )?;
                self.ticket = ticket;
                self.phase = PathPhase::ReadingPending;
                Some(words)
            }
            PathPhase::Installing | PathPhase::Clearing | PathPhase::ReadingPending => {
                cm.check_ticket(&self.ticket)?;
                cm.poll(now)?
            }
            PathPhase::Quiet if now - self.quiet_since >= Duration::from_micros(2) => {
                cm.release_path(self.route, self.target(0, 2), &self.owner);
                self.phase = PathPhase::Vacant;
                self.registers = [0; 2];
                None
            }
            _ => None,
        };
        self.now = now;
        Ok(result)
    }
    fn check_time(&self, now: Duration) -> Result<(), PathError> {
        if now < self.now {
            Err(PathError::Time)
        } else {
            Ok(())
        }
    }
    fn target(&self, offset: u16, count: u8) -> ConfigTarget {
        // Validated HopID <=127 makes these Table 8-22 register addresses <=255.
        ConfigTarget::path_registers(
            self.adapter.get(),
            u16::from(self.hop.get()) * 2 + offset,
            count,
        )
    }
}
