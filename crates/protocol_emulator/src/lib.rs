// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Models the protocol emulator in software: a bit-sliced datapath driven by a
//! five-stage pipeline. Its behaviour is specified in `docs/isa.md`.

pub mod asm;
pub mod brick;
pub mod cpu;
pub mod isa;
pub mod qdf;
pub mod qdf_firmware;
pub mod slice;
pub mod usb;
