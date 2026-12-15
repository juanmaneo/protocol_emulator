// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Public-API checks against USB4 v2.0 (November 2025), sections 5.1–5.2 and Appendix A.

// Fixture construction failures are test assertions, including in helpers outside #[test] bodies.
#![allow(clippy::expect_used)]

use protocol_emulator::usb::usb4::{
    AdapterCapabilities, AdapterNumber, HopId, PathState, RoutedHeader, TunneledHeader, Usb4Error,
    Usb4Router,
};

fn adapter(value: u8) -> AdapterNumber {
    AdapterNumber::new(value).expect("fixture adapter must be a non-control six-bit number")
}

fn hop(value: u8) -> HopId {
    HopId::new(value).expect("fixture HopID must fit seven bits")
}

fn header(value: u8) -> TunneledHeader {
    TunneledHeader::new(1, hop(value), 8).expect("fixture header must describe a tunneled packet")
}

fn lane(max_input: u8, max_output: u8) -> AdapterCapabilities {
    AdapterCapabilities::Lane {
        max_input: hop(max_input),
        max_output: hop(max_output),
    }
}

fn lane_router() -> Usb4Router {
    let mut router = Usb4Router::new();
    for number in 1..=3 {
        router
            .register_adapter(adapter(number), lane(31, 31))
            .expect("fixture adapters must have distinct numbers");
    }
    router
}

fn configured_router() -> Usb4Router {
    let mut router = lane_router();
    router
        .install_path(adapter(1), hop(8), adapter(2), hop(9))
        .expect("fixture path must fit both adapters and be unallocated");
    router
}

#[test]
fn data_adapter_numbers_exclude_control_and_values_above_six_bits() {
    for invalid in [0, 64, 255] {
        assert_eq!(
            AdapterNumber::new(invalid),
            Err(Usb4Error::AdapterNumberOutOfRange(invalid)),
            "control and out-of-width adapters must be rejected"
        );
    }
    for valid in [1, 63] {
        assert_eq!(
            adapter(valid).get(),
            valid,
            "both adapter bounds are inclusive"
        );
    }
}

#[test]
fn hop_ids_fit_exactly_seven_bits() {
    for invalid in [128, 255] {
        assert_eq!(
            HopId::new(invalid),
            Err(Usb4Error::HopIdOutOfRange(invalid)),
            "HopIDs must not be truncated to seven bits"
        );
    }
    for valid in [0, 127] {
        assert_eq!(hop(valid).get(), valid, "raw HopIDs include zero and 127");
    }
}

#[test]
fn header_encoder_matches_appendix_a_example_three() {
    assert_eq!(
        header(1).raw(),
        0x1001_08da,
        "Appendix A.1 gives HEC DA for header fields 10 01 08"
    );
}

#[test]
fn header_decoder_accepts_all_three_appendix_a_hec_vectors() {
    for (raw, expected_hop) in [(0xd0ff_13d4, 127), (0xf0df_1137, 95), (0x1001_08da, 1)] {
        let decoded = TunneledHeader::decode(raw).expect("Appendix A.1 vector must pass HEC");
        assert_eq!(
            decoded.raw(),
            raw,
            "valid headers must retain reserved bits"
        );
        assert_eq!(decoded.hop_id(), hop(expected_hop), "HopID excludes bit 23");
    }
}

#[test]
fn a_256_byte_payload_has_zero_encoded_length() {
    assert_eq!(
        TunneledHeader::new(1, hop(127), 256)
            .expect("maximum payload length is legal")
            .raw(),
        0x107f_0096,
        "256 payload bytes must use a zero length byte and its corresponding HEC"
    );
    assert_eq!(
        TunneledHeader::new(15, hop(127), 1)
            .expect("maximum PDF and minimum length are legal")
            .raw()
            & 0xffff_ff00,
        0xf07f_0100,
        "header field boundary values must be preserved"
    );
}

#[test]
fn header_encoder_rejects_an_oversized_protocol_field() {
    assert_eq!(
        TunneledHeader::new(16, hop(8), 8),
        Err(Usb4Error::ProtocolFieldOutOfRange(16)),
        "PDF is four bits, not an arbitrary byte"
    );
}

#[test]
fn header_encoder_rejects_invalid_payload_lengths() {
    for invalid in [0, 257, u16::MAX] {
        assert_eq!(
            TunneledHeader::new(1, hop(8), invalid),
            Err(Usb4Error::PayloadLengthOutOfRange(invalid)),
            "a tunneled header must describe 1 through 256 unpadded payload bytes"
        );
    }
}

#[test]
fn control_hop_is_not_accepted_as_a_tunneled_header() {
    assert_eq!(
        TunneledHeader::new(1, hop(0), 8),
        Err(Usb4Error::ControlHopId),
        "the source API must not emit a tunneled packet with control HopID"
    );
    assert_eq!(
        TunneledHeader::decode(0x1000_08cf),
        Err(Usb4Error::ControlHopId),
        "even a valid HEC cannot turn HopID zero into a tunneled packet"
    );
}

#[test]
fn supplemental_id_is_rejected_after_hec_validation() {
    assert_eq!(
        TunneledHeader::decode(0x1801_088b),
        Err(Usb4Error::SupplementalIdSet),
        "a valid HEC with SuppID set is outside tunneled-header routing"
    );
}

#[test]
fn every_single_bit_header_error_is_corrected_before_packet_classification() {
    for raw in [0xd0ff_13d4, 0xf0df_1137, 0x1001_08da] {
        for bit in 0..32 {
            let corrupted = raw ^ (1_u32 << bit);
            assert_eq!(
                TunneledHeader::decode(corrupted)
                    .expect("all single-bit errors in a 32-bit header must be correctable")
                    .raw(),
                raw,
                "header {raw:08x}, flipped bit {bit}, must recover even HopID/SuppID/HEC bits"
            );
        }
    }
}

#[test]
fn every_two_bit_error_in_the_example_header_is_uncorrectable() {
    let raw = 0x1001_08da;
    for first in 0..32 {
        for second in first + 1..32 {
            let corrupted = raw ^ (1_u32 << first) ^ (1_u32 << second);
            assert_eq!(
                TunneledHeader::decode(corrupted),
                Err(Usb4Error::UncorrectableHec {
                    received: corrupted,
                }),
                "bits {first} and {second} must not be miscorrected as a single-bit error"
            );
        }
    }
}

#[test]
fn duplicate_adapter_registration_preserves_original_capabilities() {
    let mut router = lane_router();
    assert_eq!(
        router.register_adapter(
            adapter(1),
            AdapterCapabilities::HostInterface { max_hop: hop(127) }
        ),
        Err(Usb4Error::AdapterAlreadyRegistered(adapter(1))),
        "registration must not silently replace a live adapter's routing limits"
    );
    assert_eq!(
        router.install_path(adapter(1), hop(1), adapter(2), hop(8)),
        Err(Usb4Error::InputHopUnsupported {
            adapter: adapter(1),
            hop: hop(1),
        }),
        "the original Lane Adapter must still reject host-only HopID 1"
    );
}

#[test]
fn both_adapters_must_be_registered_before_installing_a_path() {
    let mut router = Usb4Router::default();
    assert_eq!(
        router.install_path(adapter(1), hop(8), adapter(2), hop(8)),
        Err(Usb4Error::UnknownAdapter(adapter(1))),
        "unknown ingress must not create an entry"
    );
    router
        .register_adapter(adapter(1), lane(31, 31))
        .expect("first adapter registration must succeed");
    assert_eq!(
        router.install_path(adapter(1), hop(8), adapter(2), hop(8)),
        Err(Usb4Error::UnknownAdapter(adapter(2))),
        "unknown output must not create an entry or reserve its HopID"
    );
    router
        .register_adapter(adapter(2), lane(31, 31))
        .expect("second adapter registration must succeed");
    router
        .install_path(adapter(1), hop(8), adapter(2), hop(8))
        .expect("failed attempts must not consume either allocation");
}

#[test]
fn routing_an_unknown_ingress_reports_the_missing_adapter() {
    assert_eq!(
        Usb4Router::new().route_header(adapter(1), header(8)),
        Err(Usb4Error::UnknownAdapter(adapter(1))),
        "routing requires a registered ingress adapter"
    );
}

#[test]
fn an_unconfigured_supported_input_has_valid_clear() {
    assert_eq!(
        lane_router().route_header(adapter(1), header(8)),
        Err(Usb4Error::InactivePath {
            ingress: adapter(1),
            input: hop(8),
        }),
        "the default path entry must drop rather than fabricate a route"
    );
}

#[test]
fn input_limits_and_reserved_hops_are_checked_for_every_adapter_kind() {
    for capabilities in [
        lane(12, 31),
        AdapterCapabilities::Protocol {
            max_input: hop(12),
            max_output: hop(31),
        },
        AdapterCapabilities::HostInterface { max_hop: hop(12) },
    ] {
        let mut router = Usb4Router::new();
        router
            .register_adapter(adapter(1), capabilities)
            .expect("ingress fixture must register");
        router
            .register_adapter(adapter(2), lane(31, 31))
            .expect("output fixture must register");
        for invalid in [0, 13] {
            assert_eq!(
                router.install_path(adapter(1), hop(invalid), adapter(2), hop(8)),
                Err(Usb4Error::InputHopUnsupported {
                    adapter: adapter(1),
                    hop: hop(invalid),
                }),
                "zero and values beyond Max Input HopID must be rejected"
            );
        }
        assert_eq!(
            router.route_header(adapter(1), header(13)),
            Err(Usb4Error::InputHopUnsupported {
                adapter: adapter(1),
                hop: hop(13),
            }),
            "an out-of-range input must be dropped even without a configured path"
        );
        router
            .install_path(adapter(1), hop(12), adapter(2), hop(8))
            .expect("the input maximum itself must be legal and unallocated");
    }
}

#[test]
fn lane_and_protocol_inputs_reserve_hops_one_through_seven() {
    for capabilities in [
        lane(31, 31),
        AdapterCapabilities::Protocol {
            max_input: hop(31),
            max_output: hop(31),
        },
    ] {
        let mut router = Usb4Router::new();
        router
            .register_adapter(adapter(1), capabilities)
            .expect("ingress fixture must register");
        router
            .register_adapter(adapter(2), lane(31, 31))
            .expect("egress fixture must register");
        for reserved in 1..=7 {
            let expected = Usb4Error::InputHopUnsupported {
                adapter: adapter(1),
                hop: hop(reserved),
            };
            assert_eq!(
                router.install_path(adapter(1), hop(reserved), adapter(2), hop(8)),
                Err(expected),
                "non-host interfaces cannot allocate link-management HopIDs"
            );
            assert_eq!(
                router.route_header(adapter(1), header(reserved)),
                Err(expected),
                "a non-host interface must not interpret low HopIDs as tunnel traffic"
            );
        }
    }
}

#[test]
fn output_limits_and_reserved_hops_are_checked_for_every_adapter_kind() {
    for capabilities in [
        lane(31, 12),
        AdapterCapabilities::Protocol {
            max_input: hop(31),
            max_output: hop(12),
        },
        AdapterCapabilities::HostInterface { max_hop: hop(12) },
    ] {
        let mut router = Usb4Router::new();
        router
            .register_adapter(adapter(1), lane(31, 31))
            .expect("ingress fixture must register");
        router
            .register_adapter(adapter(2), capabilities)
            .expect("egress fixture must register");
        for invalid in [0, 13] {
            assert_eq!(
                router.install_path(adapter(1), hop(8), adapter(2), hop(invalid)),
                Err(Usb4Error::OutputHopUnsupported {
                    adapter: adapter(2),
                    hop: hop(invalid),
                }),
                "zero and values beyond Max Output HopID must be rejected"
            );
        }
        router
            .install_path(adapter(1), hop(8), adapter(2), hop(12))
            .expect("output maximum must be legal and failed installs must not reserve input");
    }
}

#[test]
fn lane_and_protocol_outputs_reserve_hops_one_through_seven() {
    for capabilities in [
        lane(31, 31),
        AdapterCapabilities::Protocol {
            max_input: hop(31),
            max_output: hop(31),
        },
    ] {
        let mut router = Usb4Router::new();
        router
            .register_adapter(adapter(1), lane(31, 31))
            .expect("ingress fixture must register");
        router
            .register_adapter(adapter(2), capabilities)
            .expect("egress fixture must register");
        for reserved in 1..=7 {
            assert_eq!(
                router.install_path(adapter(1), hop(8), adapter(2), hop(reserved)),
                Err(Usb4Error::OutputHopUnsupported {
                    adapter: adapter(2),
                    hop: hop(reserved),
                }),
                "only Host Interface Adapter egress can use HopIDs below eight"
            );
        }
    }
}

#[test]
fn host_interface_can_use_low_hops_in_both_directions() {
    let mut router = Usb4Router::new();
    router
        .register_adapter(
            adapter(1),
            AdapterCapabilities::HostInterface { max_hop: hop(7) },
        )
        .expect("host interface fixture must register");
    router
        .register_adapter(adapter(2), lane(31, 31))
        .expect("lane fixture must register");
    for low in 1..=7 {
        router
            .install_path(adapter(1), hop(low), adapter(2), hop(low + 7))
            .expect("host-originated low HopID must be allocatable");
        router
            .install_path(adapter(2), hop(low + 7), adapter(1), hop(low))
            .expect("host-destined low HopID must be allocatable");
        assert_eq!(
            router
                .route_header(adapter(1), header(low))
                .expect("host path must route")
                .header,
            header(low + 7),
            "host low HopID must be translated before leaving a lane"
        );
        assert_eq!(
            router
                .route_header(adapter(2), header(low + 7))
                .expect("reverse path must route")
                .header,
            header(low),
            "the reverse path may translate back to a host-only low HopID"
        );
    }
}

#[test]
fn highest_adapter_and_hop_numbers_are_usable() {
    let mut router = Usb4Router::new();
    router
        .register_adapter(adapter(1), lane(127, 127))
        .expect("ingress fixture must register");
    router
        .register_adapter(
            adapter(63),
            AdapterCapabilities::Protocol {
                max_input: hop(127),
                max_output: hop(127),
            },
        )
        .expect("adapter number 63 must register");
    router
        .install_path(adapter(1), hop(127), adapter(63), hop(127))
        .expect("both upper bounds must be inclusive");
    assert_eq!(
        router.route_header(adapter(1), header(127)),
        Ok(RoutedHeader {
            output_adapter: adapter(63),
            header: header(127),
        }),
        "unchanged HopID still needs the correct egress selection"
    );
}

#[test]
fn duplicate_input_is_rejected_without_replacing_the_original_mapping() {
    let mut router = configured_router();
    assert_eq!(
        router.install_path(adapter(1), hop(8), adapter(3), hop(10)),
        Err(Usb4Error::PathAlreadyConfigured {
            ingress: adapter(1),
            input: hop(8),
        }),
        "one input HopID must not fan out or silently replace another path"
    );
    assert_eq!(
        router.route_header(adapter(1), header(8)),
        Ok(RoutedHeader {
            output_adapter: adapter(2),
            header: header(9),
        }),
        "failed replacement must leave the original mapping unchanged"
    );
}

#[test]
fn an_output_hop_is_unique_across_all_inputs_of_one_egress() {
    let mut router = lane_router();
    router
        .install_path(adapter(1), hop(8), adapter(3), hop(9))
        .expect("first allocation must succeed");
    for ingress in [1, 2] {
        assert_eq!(
            router.install_path(adapter(ingress), hop(10), adapter(3), hop(9)),
            Err(Usb4Error::OutputHopInUse {
                adapter: adapter(3),
                hop: hop(9),
            }),
            "neither the same nor another ingress may alias the output allocation"
        );
    }
    router
        .install_path(adapter(2), hop(10), adapter(3), hop(11))
        .expect("a rejected output collision must leave the input available");
}

#[test]
fn the_same_output_hop_can_be_used_on_different_egress_adapters() {
    let mut router = lane_router();
    router
        .install_path(adapter(1), hop(8), adapter(2), hop(9))
        .expect("first path must install");
    router
        .install_path(adapter(1), hop(10), adapter(3), hop(9))
        .expect("equal output HopIDs on different egress adapters must not conflict");
    for (input, output) in [(8, 2), (10, 3)] {
        assert_eq!(
            router.route_header(adapter(1), header(input)),
            Ok(RoutedHeader {
                output_adapter: adapter(output),
                header: header(9),
            }),
            "egress adapter, not just HopID, must participate in the mapping"
        );
    }
}

#[test]
fn the_same_input_hop_uses_a_separate_table_on_each_ingress() {
    let mut router = lane_router();
    router
        .install_path(adapter(1), hop(8), adapter(3), hop(9))
        .expect("first ingress path must install");
    router
        .install_path(adapter(2), hop(8), adapter(3), hop(10))
        .expect("the same input HopID is independent on another ingress");
    for (ingress, output_hop) in [(1, 9), (2, 10)] {
        assert_eq!(
            router
                .route_header(adapter(ingress), header(8))
                .expect("each ingress must find its own entry")
                .header,
            header(output_hop),
            "routing must not treat HopIDs as router-global path numbers"
        );
    }
}

#[test]
fn forwarding_preserves_pdf_reserved_and_length_bits_while_recomputing_hec() {
    let mut router = Usb4Router::new();
    for number in [1, 2] {
        router
            .register_adapter(adapter(number), lane(127, 127))
            .expect("header forwarding fixtures must register");
    }
    router
        .install_path(adapter(1), hop(95), adapter(2), hop(17))
        .expect("header fixture route must install");
    let received = TunneledHeader::decode(0xa55f_20f2).expect("independent HEC vector must decode");
    let routed = router
        .route_header(adapter(1), received)
        .expect("configured input must route");
    assert_eq!(
        routed.header.raw(),
        0xa511_207f,
        "only HopID and HEC may change, including when reserved fields are nonzero"
    );
    assert_eq!(
        TunneledHeader::decode(routed.header.raw()),
        Ok(routed.header),
        "the rewritten header must also be a valid receiver input"
    );
}

#[test]
fn figure_5_11_forward_path_remaps_at_each_router() {
    let mut router_a = lane_router();
    let mut router_b = lane_router();
    router_a
        .install_path(adapter(1), hop(10), adapter(2), hop(11))
        .expect("Figure 5-11 router A path X must install");
    router_b
        .install_path(adapter(1), hop(11), adapter(3), hop(17))
        .expect("Figure 5-11 router B path X must install");
    let source = TunneledHeader::new(7, hop(10), 65).expect("example header must encode");
    let first = router_a
        .route_header(adapter(1), source)
        .expect("router A must forward path X");
    assert_eq!(
        first.output_adapter,
        adapter(2),
        "router A egress is adapter 2"
    );
    assert_eq!(
        first.header.raw(),
        0x700b_4165,
        "router A rewrites HopID to 11"
    );
    let second = router_b
        .route_header(adapter(1), first.header)
        .expect("caller connects A adapter 2 to B adapter 1");
    assert_eq!(
        second.output_adapter,
        adapter(3),
        "router B egress is adapter 3"
    );
    assert_eq!(
        second.header.raw(),
        0x7011_41b0,
        "router B rewrites HopID to 17"
    );
}

#[test]
fn figure_5_11_reverse_path_uses_separately_configured_entries() {
    let mut router_a = lane_router();
    let mut router_b = lane_router();
    router_b
        .install_path(adapter(3), hop(18), adapter(1), hop(9))
        .expect("Figure 5-11 router B path Y must install");
    router_a
        .install_path(adapter(2), hop(9), adapter(1), hop(14))
        .expect("Figure 5-11 router A path Y must install");
    let first = router_b
        .route_header(adapter(3), header(18))
        .expect("router B must forward path Y");
    assert_eq!(
        first.output_adapter,
        adapter(1),
        "router B egress is adapter 1"
    );
    assert_eq!(
        first.header.hop_id(),
        hop(9),
        "router B rewrites to link-local HopID 9"
    );
    assert_eq!(
        router_a.route_header(adapter(2), first.header),
        Ok(RoutedHeader {
            output_adapter: adapter(1),
            header: header(14),
        }),
        "router A must use its adapter 2 table for the reverse direction"
    );
}

#[test]
fn installing_a_forward_path_does_not_create_a_reverse_path() {
    assert_eq!(
        configured_router().route_header(adapter(2), header(9)),
        Err(Usb4Error::InactivePath {
            ingress: adapter(2),
            input: hop(9),
        }),
        "USB4 paths are directional, not symmetric connections"
    );
}

#[test]
fn valid_state_controls_future_lookups_without_changing_the_mapping() {
    let mut router = configured_router();
    for _ in 0..2 {
        router
            .set_path_state(adapter(1), hop(8), PathState::Disabled)
            .expect("clearing Valid may be repeated");
    }
    assert_eq!(
        router.route_header(adapter(1), header(8)),
        Err(Usb4Error::InactivePath {
            ingress: adapter(1),
            input: hop(8),
        }),
        "clearing Valid must prevent new forwarding decisions"
    );
    router
        .set_path_state(adapter(1), hop(8), PathState::Enabled)
        .expect("snapshot re-enable assumes external hardware sequencing is complete");
    assert_eq!(
        router.route_header(adapter(1), header(8)),
        Ok(RoutedHeader {
            output_adapter: adapter(2),
            header: header(9),
        }),
        "Valid changes must preserve output adapter and HopID"
    );
}

#[test]
fn disabling_a_path_does_not_implicitly_release_either_allocation() {
    let mut router = configured_router();
    router
        .set_path_state(adapter(1), hop(8), PathState::Disabled)
        .expect("fixture path must disable");
    assert_eq!(
        router.install_path(adapter(1), hop(8), adapter(3), hop(10)),
        Err(Usb4Error::PathAlreadyConfigured {
            ingress: adapter(1),
            input: hop(8),
        }),
        "disabled input remains allocated until explicit release"
    );
    assert_eq!(
        router.install_path(adapter(3), hop(10), adapter(2), hop(9)),
        Err(Usb4Error::OutputHopInUse {
            adapter: adapter(2),
            hop: hop(9),
        }),
        "disabled output remains allocated until explicit release"
    );
    router
        .release_path(adapter(1), hop(8))
        .expect("a disabled snapshot allocation may be explicitly released");
    router
        .install_path(adapter(3), hop(10), adapter(2), hop(9))
        .expect("the released output HopID must become available");
    router
        .install_path(adapter(1), hop(8), adapter(3), hop(10))
        .expect("the released input HopID must become available");
}

#[test]
fn releasing_an_enabled_path_fails_without_affecting_forwarding() {
    let mut router = configured_router();
    assert_eq!(
        router.release_path(adapter(1), hop(8)),
        Err(Usb4Error::PathStillEnabled {
            ingress: adapter(1),
            input: hop(8),
        }),
        "an active snapshot must be disabled before its allocation is released"
    );
    assert_eq!(
        router.route_header(adapter(1), header(8)),
        Ok(RoutedHeader {
            output_adapter: adapter(2),
            header: header(9),
        }),
        "failed release must leave the entry enabled and unchanged"
    );
}

#[test]
fn state_changes_and_release_reject_missing_entries() {
    let mut router = lane_router();
    let expected = Err(Usb4Error::PathNotConfigured {
        ingress: adapter(1),
        input: hop(8),
    });
    assert_eq!(
        router.set_path_state(adapter(1), hop(8), PathState::Disabled),
        expected,
        "changing Valid must not implicitly install an entry"
    );
    assert_eq!(
        router.release_path(adapter(1), hop(8)),
        expected,
        "release must report an absent allocation"
    );
}

#[test]
fn typed_errors_have_context_at_the_text_boundary() {
    let error = Usb4Error::UncorrectableHec {
        received: 0x1001_08d9,
    };
    assert_eq!(
        error.to_string(),
        "transport header 0x100108d9 has an uncorrectable HEC",
        "the original header must remain available to diagnostic callers"
    );
    assert!(
        std::error::Error::source(&error).is_none(),
        "a leaf protocol error has no invented underlying cause"
    );
}
