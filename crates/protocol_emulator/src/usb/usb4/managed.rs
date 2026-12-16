// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Internal ownership shared by response-driven router and adapter operations.
use super::configuration::{
    ConfigError, ConfigManager, ConfigPacket, ConfigSpace, ConfigTarget, ConfigTicket, TopologyId,
};
use std::time::Duration;

#[derive(Debug)]
pub(super) struct Session {
    pub route: TopologyId,
    pub space: ConfigSpace,
    pub adapter: u8,
    pub owner: ConfigTicket,
    pub lease: ConfigTicket,
    claimed: bool,
    pending: ConfigTicket,
    waiting: bool,
    now: Duration,
}
impl Session {
    pub fn new(route: TopologyId, space: ConfigSpace, adapter: u8) -> Self {
        Self {
            route,
            space,
            adapter,
            owner: ConfigTicket::new(),
            lease: ConfigTicket::new(),
            claimed: false,
            pending: ConfigTicket::new(),
            waiting: false,
            now: Duration::ZERO,
        }
    }
    pub const fn waiting(&self) -> bool {
        self.waiting
    }
    pub fn check(&mut self, cm: &ConfigManager, now: Duration) -> Result<(), ConfigError> {
        if now < self.now {
            return Err(ConfigError::Time);
        }
        if self.claimed {
            cm.check_control(self.route, self.target(0, 0), &self.owner, &self.lease)?;
        }
        self.now = now;
        Ok(())
    }
    pub const fn target(&self, address: u16, count: u8) -> ConfigTarget {
        // All callers use spec-defined registers or already bounded capability addresses.
        ConfigTarget::discovery_registers(self.space, self.adapter, address, count)
    }
    pub fn send(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        address: u16,
        count: u8,
        data: Option<&[u32]>,
    ) -> Result<Vec<u32>, ConfigError> {
        self.send_target(cm, now, self.target(address, count), data)
    }
    pub fn send_target(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        target: ConfigTarget,
        data: Option<&[u32]>,
    ) -> Result<Vec<u32>, ConfigError> {
        let lease = cm.router_lease(self.route)?;
        let (words, ticket) = cm.request_owned(now, self.route, target, data, &self.owner)?;
        self.lease = lease;
        self.claimed = true;
        self.pending = ticket;
        self.waiting = true;
        self.now = now;
        Ok(words)
    }
    pub fn install(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        target: ConfigTarget,
        data: &[u32],
    ) -> Result<Vec<u32>, ConfigError> {
        let (words, ticket) = cm.install_path(now, self.route, target, data, &self.owner)?;
        self.pending = ticket;
        self.waiting = true;
        self.now = now;
        Ok(words)
    }
    pub fn poll(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
    ) -> Result<Option<Vec<u32>>, ConfigError> {
        cm.check_ticket(&self.pending)?;
        let result = cm.poll(now)?;
        self.now = now;
        Ok(result)
    }
    pub fn response(
        &mut self,
        cm: &mut ConfigManager,
        now: Duration,
        words: &[u32],
    ) -> Result<ConfigPacket, ConfigError> {
        cm.check_ticket(&self.pending)?;
        let response = cm.response(now, words)?;
        self.waiting = false;
        self.now = now;
        Ok(response)
    }
    // Public operations call check() once before I/O; no interleaving occurs in between.
    pub fn release(&self, cm: &mut ConfigManager) {
        cm.release_control(&self.owner);
    }
}
