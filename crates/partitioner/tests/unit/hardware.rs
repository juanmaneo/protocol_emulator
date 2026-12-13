// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use partitioner::PartitionError;
use partitioner::hardware::{CPUS, ETPUS, Hardware, Link, Side, Site};

/// Lists the sites a route visits, from `from` to `to`, both ends included.
fn visited(hw: &Hardware, from: Site, to: Site) -> Vec<Site> {
    let mut at = from;
    let mut sites = vec![from];
    for &link_index in hw
        .route(from, to)
        .expect("a route exists between connected sites")
    {
        let link = hw.links()[link_index];
        at = if link.a == at { link.b } else { link.a };
        sites.push(at);
    }
    sites
}

#[test]
fn neighbouring_cpus_are_one_hop_apart() {
    let hw = Hardware::grid();
    assert_eq!(
        hw.route(Site::Cpu(0), Site::Cpu(1)).map(<[usize]>::len),
        Some(1)
    );
}

#[test]
fn every_bridge_reaches_every_cpu_in_one_hop() {
    let hw = Hardware::grid();
    for side in Side::ALL {
        for cpu in 0..CPUS {
            assert_eq!(
                hw.route(Site::Bridge(side), Site::Cpu(cpu))
                    .map(<[usize]>::len),
                Some(1),
                "{side} bridge to tiny CPU {cpu}"
            );
        }
    }
}

#[test]
fn opposite_bridges_meet_at_a_cpu() {
    let hw = Hardware::grid();
    for (from, to) in [(Side::East, Side::West), (Side::North, Side::South)] {
        let path = visited(&hw, Site::Bridge(from), Site::Bridge(to));
        assert_eq!(path.len(), 3, "{from} to {to}");
        assert!(
            matches!(path[1], Site::Cpu(_)),
            "{from} to {to} via {:?}",
            path[1]
        );
    }
}

#[test]
fn each_etpu_reaches_its_two_bridges_in_one_hop() {
    let hw = Hardware::grid();
    let neighbours = [
        (0, [Side::North, Side::East]),
        (1, [Side::North, Side::West]),
        (2, [Side::South, Side::East]),
        (3, [Side::South, Side::West]),
    ];
    for (etpu, sides) in neighbours {
        for side in Side::ALL {
            let hops = hw
                .route(Site::Etpu(etpu), Site::Bridge(side))
                .map(<[usize]>::len);
            if sides.contains(&side) {
                assert_eq!(hops, Some(1), "eTPU {etpu} to {side}");
            } else {
                assert!(hops.is_some_and(|n| n > 1), "eTPU {etpu} to {side}");
            }
        }
    }
}

#[test]
fn no_route_passes_through_an_etpu() {
    let hw = Hardware::grid();
    for from in Site::all() {
        for to in Site::all() {
            let path = visited(&hw, from, to);
            for site in path.iter().skip(1).rev().skip(1) {
                assert!(
                    !matches!(site, Site::Etpu(_)),
                    "{from} to {to} relays through {site}"
                );
            }
        }
    }
}

#[test]
fn unknown_site_has_no_route() {
    let hw = Hardware::grid();
    assert_eq!(hw.route(Site::Cpu(CPUS), Site::Cpu(0)), None);
}

#[test]
fn link_to_a_missing_site_is_rejected() {
    let link = Link {
        a: Site::Cpu(0),
        b: Site::Etpu(ETPUS),
        wires: 1,
    };
    let error = Hardware::new(1, 1, vec![link]).expect_err("the link ends off the grid");
    assert_eq!(error, PartitionError::InvalidLink { index: 0 });
}
