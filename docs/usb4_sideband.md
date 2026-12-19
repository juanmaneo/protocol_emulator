# USB4 sideband symbol examples

## Authoritative evidence

Source consulted on 2026-12-19:

- **Document:** *Universal Serial Bus 4 (USB4®) Specification*, **Version 2.0,
  November 2025**. Its release history lists “2.0 with Errata and ECN through
  November 19, 2025.”
- **Publisher:** USB Promoter Group, through the USB Implementers Forum (USB-IF).
- **Document library:** <https://www.usb.org/document-library/usb4r-specification>
- **Official archive:**
  <https://www.usb.org/sites/default/files/USB4%20Specification%20November%202025.zip>,
  containing `USB4 Specification 2.0 November 2025 - CLEAN.pdf`.

Page numbers below are the specification's printed page numbers.

| Logic-level fact | Exact location | Verified contract |
| --- | --- | --- |
| Wire direction | Section 4.1, page 116 | Transactions are sent over the **SBTX** wire and received over the **SBRX** wire. |
| Symbol format | Section 4.1.1.1, page 117 | Every symbol uses 10-bit Start/Stop encoding: a Start bit (logical 0), eight payload bits, and a Stop bit (logical 1). |
| Bit and symbol order | Section 4.1.1.1 and Figure 4-2, page 118 | Symbols within a transaction are sent in ascending order; bits within a symbol are sent from bit 0 through bit 7. |
| Nominal rate and unit interval | Section 3.3, page 113; Table 3-32, `SBX_UI`, page 114 | The Sideband Channel operates at **1 Mbps**; `SBX_UI` is 970–1030 ns. |
| Initial SBTX state | Section 4.1.2.1, page 142 | During Lane Initialization Phase 1, a USB4 Port drives SBTX to logic low by default. |

## Comparison with the examples

The existing assembly implements the verified **symbol-level** contract:

- One bit takes 96 cycles. At 96 MHz this is 1 µs, hence the nominal 1 Mb/s rate;
  one 10-bit symbol takes 960 cycles.
- TX emits a low Start bit, payload bits 0 through 7 (LSB first), and a high Stop
  bit. RX assembles payload in that same order and checks the Stop bit.
- The TX/RX roles correspond to the specification's SBTX/SBRX directions.
  `pins_out` bit 0 for TXD and `pins_in` bit 0 for RXD are local emulator mappings,
  not pin numbers assigned by the USB4 specification.

The TX image uses 20 IMEM words and the RX image uses 28, both within the 64-word
limit.

## Scope and local choices

These programs are **not complete USB4 sideband transaction controllers**. Section
4.1.1.2 defines LT, ELT, AT, and RT transaction formats; Figure 4-4 and Table 4-14
define transaction receive decoding. The examples do not generate or parse transaction
delimiters or CRCs, and repeated payload bytes such as `0xA5` are demonstration
symbols rather than complete transactions.

The specified high Stop bit must not be generalized into a universal idle-high rule:
Section 4.1.2.1 explicitly requires SBTX low by default in Phase 1. The initial high
interval, optional high gaps in RX test stimuli, TX reset-low prefix, RX result
pulses, and bad-Stop recovery are local example/test choices. The focused tests check
those choices together with the verified symbol framing, order, and logic timing.
They make no transaction-level, electrical, or PHY compliance claim.
