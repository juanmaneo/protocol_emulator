// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use super::{Bridge, CLIENTS, Request};

#[test]
fn round_robin_grants_all_three_contending_clients_and_tags_two_clock_responses() {
    let mut bridge = Bridge::default();
    bridge.set_word(10, 0xA00A);
    bridge.set_word(11, 0xB00B);
    bridge.set_word(12, 0xC00C);
    let requests = std::array::from_fn(|client| {
        Some(Request {
            write: false,
            addr: 10 + client as u8,
            wdata: 0,
        })
    });

    for cycle in 0..CLIENTS + 1 {
        let expected = cycle % CLIENTS;
        let (client, request) = bridge.arbitrate(&requests).expect("contending request");
        assert_eq!(client, expected);
        bridge.clock(Some((client, request)));

        if cycle == 0 {
            assert!((0..CLIENTS).all(|id| bridge.response(id).is_none()));
        } else {
            let response_owner = (cycle - 1) % CLIENTS;
            assert_eq!(
                bridge.response(response_owner),
                Some(bridge.word(10 + response_owner as u8))
            );
            for other in 0..CLIENTS {
                if other != response_owner {
                    assert!(bridge.response(other).is_none());
                }
            }
        }
    }
}

#[test]
fn write_response_is_tagged_and_reports_written_value_after_two_clocks() {
    let mut bridge = Bridge::default();
    let write = Request {
        write: true,
        addr: 7,
        wdata: 0xCAFE,
    };
    bridge.clock(Some((2, write)));
    assert!(bridge.response(2).is_none());
    bridge.clock(None);
    assert_eq!(bridge.response(2), Some(0xCAFE));
    assert!(bridge.response(1).is_none());
    assert_eq!(bridge.word(7), 0xCAFE);
}
