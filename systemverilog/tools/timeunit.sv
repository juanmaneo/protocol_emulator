// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Compilation-unit time unit for the Icarus runs that include the PDK SRAM behavioural models.
//
// The PDK models declare `timescale 1ns/10ps; our sources declare nothing (Tiny Tapeout template
// rule) and take 1ns/1ps from systemverilog/tools/timescale.f. Given first on the iverilog command line, this
// file gives every untimed design element an explicit 1ns/1ps time unit, so nothing inherits the
// PDK's `timescale and nothing mixes default and explicit units. The PDK models must come last.
timeunit 1ns;
timeprecision 1ps;
