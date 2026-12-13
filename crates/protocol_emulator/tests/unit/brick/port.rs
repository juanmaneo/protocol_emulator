// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use super::CpuPort;
use crate::cpu::DataMemory;

#[test]
fn out_of_range_access_completes_without_requesting_sram() {
    let mut port = CpuPort::default();
    assert_eq!(port.access(false, 32, 0), Some(0));
    assert!(port.request().is_none());
    assert_eq!(port.access(true, 127, 0xDEAD_BEEF), Some(0));
    assert!(port.request().is_none());
}

#[test]
fn cpu_access_requests_low_half_before_high_half() {
    let mut port = CpuPort::default();
    assert_eq!(port.access(false, 3, 0), None);
    assert_eq!(port.request().map(|request| request.addr), Some(6));
    port.grant(true);
    port.begin_cycle(Some(0x5678));

    assert_eq!(port.access(false, 3, 0), None);
    assert_eq!(port.request().map(|request| request.addr), Some(7));
    port.grant(true);
    port.begin_cycle(Some(0x1234));

    assert_eq!(port.access(false, 3, 0), Some(0x1234_5678));
    assert!(port.request().is_none());
}
