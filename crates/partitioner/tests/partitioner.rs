// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

// Integration fixtures use assertions to report setup failures directly.
#![allow(clippy::expect_used, clippy::panic)]

#[path = "unit/cost.rs"]
mod cost;
#[path = "unit/graph.rs"]
mod graph;
#[path = "unit/hardware.rs"]
mod hardware;
#[path = "unit/output.rs"]
mod output;
#[path = "unit/placement.rs"]
mod placement;
#[path = "unit/search.rs"]
mod search;
#[path = "unit/software.rs"]
mod software;
