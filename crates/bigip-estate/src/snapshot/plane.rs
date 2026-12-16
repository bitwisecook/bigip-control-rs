// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeMap, HashMap},
    net::IpAddr,
};

use ipnet::IpNet;

use crate::Endpoint;

/// All that the estate says on the addresses of one space.
#[derive(Debug, Default)]
pub(super) struct Plane {
    /// The length is the first key, because the longest prefix applies.
    prefixes: BTreeMap<u8, HashMap<IpNet, Vec<Entry>>>,
    listeners: HashMap<(IpAddr, Option<u16>), Vec<usize>>,
    /// Translations that only a function knows, from the outside and from the
    /// inside.
    pub(super) unknown_outside: Vec<usize>,
    pub(super) unknown_inside: Vec<usize>,
}

/// Each number is the index of an item in the snapshot.
#[derive(Clone, Copy, Debug)]
pub(super) enum Entry {
    Network(usize),
    Interface(usize),
    Route(usize),
    /// The outside range of a translation.
    Outside(usize),
    /// The inside range of a translation.
    Inside(usize),
}

impl Plane {
    pub(super) fn add(&mut self, prefix: IpNet, entry: Entry) {
        self.prefixes
            .entry(prefix.prefix_len())
            .or_default()
            .entry(prefix.trunc())
            .or_default()
            .push(entry);
    }

    pub(super) fn listen(&mut self, address: Endpoint, listener: usize) {
        self.listeners
            .entry((address.address, address.port))
            .or_default()
            .push(listener);
    }

    /// The entries that contain an address, the longest prefix first.
    pub(super) fn find(&self, address: IpAddr) -> impl Iterator<Item = Entry> + '_ {
        self.prefixes
            .iter()
            .rev()
            .filter_map(move |(length, entries)| {
                entries.get(&IpNet::new(address, *length).ok()?.trunc())
            })
            .flatten()
            .copied()
    }

    /// The listeners for a port. A listener for all ports applies only if there
    /// is no listener for the port, as on BIG-IP.
    pub(super) fn listeners(&self, at: Endpoint) -> &[usize] {
        self.listeners
            .get(&(at.address, at.port))
            .or_else(|| self.listeners.get(&(at.address, None)))
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn has_listener(&self, address: IpAddr) -> bool {
        self.listeners.keys().any(|(at, _)| *at == address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_prefix_of_the_same_family_is_first() {
        let mut plane = Plane::default();
        for (index, prefix) in ["0.0.0.0/0", "10.0.0.0/8", "10.1.0.0/16", "::/0"]
            .iter()
            .enumerate()
        {
            plane.add(prefix.parse().unwrap(), Entry::Route(index));
        }
        let found = |address: &str| -> Vec<usize> {
            let entries = plane.find(address.parse().unwrap());
            entries
                .filter_map(|entry| match entry {
                    Entry::Route(index) => Some(index),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(found("10.1.2.3"), [2, 1, 0]);
        assert_eq!(found("192.0.2.1"), [0]);
        assert_eq!(found("2001:db8::1"), [3]);
    }
}
