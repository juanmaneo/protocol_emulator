// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

// Assertions are the intended failure mechanism for integration tests.
#![allow(clippy::expect_used, clippy::panic)]

#[path = "unit/asm.rs"]
mod asm;
#[path = "unit/brick/bridge.rs"]
mod bridge;
#[path = "unit/brick/dual.rs"]
mod dual;
#[path = "unit/isa.rs"]
mod isa;
#[path = "unit/brick/port.rs"]
mod port;
#[path = "unit/slice.rs"]
mod slice;
