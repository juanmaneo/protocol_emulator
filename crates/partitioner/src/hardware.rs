// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Holds the sites a task can sit on and the links between them. The layout is the full
//! connectivity target in `docs/architecture.md`: four tiny CPUs in a U, a bridge on each side of
//! the CPU block and an eTPU in each corner.

use std::collections::VecDeque;
use std::fmt;

use protocol_emulator::isa::IMEM_WORDS;

use crate::PartitionError;

/// Holds the tiny CPUs in the 32-bit grid.
pub const CPUS: usize = 4;
/// Holds the bridges, one per side of the CPU block.
pub const BRIDGES: usize = 4;
/// Holds the eTPUs, one per corner.
pub const ETPUS: usize = 4;
/// Holds the number of sites. Every valid site has an index below this.
pub const SITES: usize = CPUS + BRIDGES + ETPUS;
/// Holds the SRAM words in one bridge, the 64 × 16 macro.
pub const SRAM_WORDS: usize = 64;
/// Holds the wires between two neighbouring tiny CPUs, links L1 to L3.
pub const CPU_LINK_WIRES: u32 = 8;
/// Holds the wires between a bridge and a tiny CPU, the pin bus.
pub const PIN_BUS_WIRES: u32 = 8;
/// Holds the wires between an eTPU and a bridge: 16 bits of operands in and 32 bits of results
/// out, as in `docs/architecture.md`.
pub const ETPU_PORT_WIRES: u32 = 16 + 32;

/// Names a side of the CPU block, where one bridge sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    North,
    East,
    West,
    South,
}

impl Side {
    pub const ALL: [Side; BRIDGES] = [Side::North, Side::East, Side::West, Side::South];

    pub const fn ordinal(self) -> usize {
        match self {
            Side::North => 0,
            Side::East => 1,
            Side::West => 2,
            Side::South => 3,
        }
    }
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Side::North => "North",
            Side::East => "East",
            Side::West => "West",
            Side::South => "South",
        };
        f.write_str(name)
    }
}

/// Names one place a task can sit: a tiny CPU, a bridge or an eTPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Site {
    Cpu(usize),
    Bridge(Side),
    Etpu(usize),
}

impl Site {
    /// Lists every valid site in index order, so a search over sites is deterministic.
    pub fn all() -> impl Iterator<Item = Site> {
        (0..CPUS)
            .map(Site::Cpu)
            .chain(Side::ALL.into_iter().map(Site::Bridge))
            .chain((0..ETPUS).map(Site::Etpu))
    }

    pub const fn is_valid(self) -> bool {
        match self {
            Site::Cpu(i) => i < CPUS,
            Site::Bridge(_) => true,
            Site::Etpu(i) => i < ETPUS,
        }
    }

    /// Returns the position of the site in `Site::all`. Only a valid site has one.
    pub const fn index(self) -> usize {
        match self {
            Site::Cpu(i) => i,
            Site::Bridge(side) => CPUS + side.ordinal(),
            Site::Etpu(i) => CPUS + BRIDGES + i,
        }
    }

    /// Tells whether traffic may pass through the site. An eTPU has no router, so it can end a
    /// route but never carry one.
    pub const fn can_relay(self) -> bool {
        !matches!(self, Site::Etpu(_))
    }
}

impl fmt::Display for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Site::Cpu(i) => write!(f, "tiny CPU {i}"),
            Site::Bridge(side) => write!(f, "{side} bridge"),
            Site::Etpu(i) => write!(f, "eTPU {i}"),
        }
    }
}

/// Connects two sites with a bundle of wires. Traffic over a link may not exceed its wires per
/// cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub a: Site,
    pub b: Site,
    pub wires: u32,
}

/// Holds the capacities and links of a grid, with the shortest route between every pair of sites.
#[derive(Clone, Debug)]
pub struct Hardware {
    imem_words: usize,
    sram_words: usize,
    links: Vec<Link>,
    routes: Vec<Vec<Option<Vec<usize>>>>,
}

impl Hardware {
    /// Builds a grid with the given capacities. Every link must end at a valid site.
    pub fn new(
        imem_words: usize,
        sram_words: usize,
        links: Vec<Link>,
    ) -> Result<Self, PartitionError> {
        if let Some(index) = links
            .iter()
            .position(|link| !(link.a.is_valid() && link.b.is_valid()))
        {
            return Err(PartitionError::InvalidLink { index });
        }
        Ok(Self::build(imem_words, sram_words, links))
    }

    /// Returns the grid of `docs/architecture.md`, with the CMOS5L instruction memory and bridge
    /// SRAM.
    pub fn grid() -> Self {
        Self::build(IMEM_WORDS, SRAM_WORDS, grid_links())
    }

    fn build(imem_words: usize, sram_words: usize, links: Vec<Link>) -> Self {
        let routes = route_table(&links);
        Self {
            imem_words,
            sram_words,
            links,
            routes,
        }
    }

    pub const fn imem_words(&self) -> usize {
        self.imem_words
    }

    pub const fn sram_words(&self) -> usize {
        self.sram_words
    }

    pub fn links(&self) -> &[Link] {
        &self.links
    }

    /// Returns the indices of the links a bit crosses from `from` to `to`, in order. A route to the
    /// site itself is empty. Returns nothing when the sites are not connected.
    pub fn route(&self, from: Site, to: Site) -> Option<&[usize]> {
        if !from.is_valid() || !to.is_valid() {
            return None;
        }
        self.routes.get(from.index())?.get(to.index())?.as_deref()
    }
}

/// Lists the links of the grid in `docs/architecture.md`. Every bridge reaches every CPU over its
/// own pin-bus link, because the doc does not yet say where each bridge meets the U.
fn grid_links() -> Vec<Link> {
    let cpu_chain = (0..CPUS - 1).map(|i| Link {
        a: Site::Cpu(i),
        b: Site::Cpu(i + 1),
        wires: CPU_LINK_WIRES,
    });
    let pin_buses = Side::ALL.into_iter().flat_map(|side| {
        (0..CPUS).map(move |cpu| Link {
            a: Site::Bridge(side),
            b: Site::Cpu(cpu),
            wires: PIN_BUS_WIRES,
        })
    });
    let operand_ports = [
        (0, Side::North),
        (0, Side::East),
        (1, Side::North),
        (1, Side::West),
        (2, Side::South),
        (2, Side::East),
        (3, Side::South),
        (3, Side::West),
    ]
    .into_iter()
    .map(|(etpu, side)| Link {
        a: Site::Etpu(etpu),
        b: Site::Bridge(side),
        wires: ETPU_PORT_WIRES,
    });
    cpu_chain.chain(pin_buses).chain(operand_ports).collect()
}

/// Returns the shortest route between every pair of sites. The links are validated before this
/// runs, so every index is in range.
fn route_table(links: &[Link]) -> Vec<Vec<Option<Vec<usize>>>> {
    let mut adjacency: Vec<Vec<(usize, usize)>> = vec![Vec::new(); SITES];
    for (link_index, link) in links.iter().enumerate() {
        let (a, b) = (link.a.index(), link.b.index());
        adjacency[a].push((b, link_index));
        adjacency[b].push((a, link_index));
    }
    for neighbours in &mut adjacency {
        neighbours.sort_unstable();
    }
    let relay: Vec<bool> = Site::all().map(Site::can_relay).collect();
    (0..SITES)
        .map(|source| shortest_routes(source, &adjacency, &relay))
        .collect()
}

/// Finds the fewest-link route from `source` to every site with a breadth-first search. Neighbours
/// are visited in index order, so a tie always resolves the same way.
fn shortest_routes(
    source: usize,
    adjacency: &[Vec<(usize, usize)>],
    relay: &[bool],
) -> Vec<Option<Vec<usize>>> {
    let mut parent: Vec<Option<(usize, usize)>> = vec![None; SITES];
    let mut seen = [false; SITES];
    seen[source] = true;
    let mut queue = VecDeque::from([source]);
    while let Some(site) = queue.pop_front() {
        if site != source && !relay[site] {
            continue;
        }
        for &(next, link) in &adjacency[site] {
            if !seen[next] {
                seen[next] = true;
                parent[next] = Some((site, link));
                queue.push_back(next);
            }
        }
    }
    (0..SITES)
        .map(|target| {
            if !seen[target] {
                return None;
            }
            let mut path = Vec::new();
            let mut at = target;
            while let Some((previous, link)) = parent[at] {
                path.push(link);
                at = previous;
            }
            path.reverse();
            Some(path)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lists the sites a route visits, from `from` to `to`, both ends included.
    fn visited(hw: &Hardware, from: Site, to: Site) -> Vec<Site> {
        let mut at = from;
        let mut sites = vec![from];
        for &link_index in hw.route(from, to).unwrap_or_default() {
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
}
