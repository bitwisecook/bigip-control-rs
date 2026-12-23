// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An object that one text defines two times, where the reader could not merge
//! the definitions: no record of a device says what BIG-IP makes of them. The
//! object is ambiguous when they differ.

use std::collections::BTreeMap;

use bigip_object::{Input, Kind};

use crate::Native;

type Name = (Kind, Option<Box<str>>);

/// The places in `inputs` of each object that a text defines two times or
/// more with different settings. Two reads of a live device are not two
/// definitions: they have no span, or not the same revision.
pub(crate) fn differing(inputs: &[Native]) -> BTreeMap<Name, Vec<usize>> {
    let mut places: BTreeMap<Name, Vec<usize>> = BTreeMap::new();
    for (place, native) in inputs.iter().enumerate() {
        if native.input.span.is_some() {
            let name = (native.input.kind.clone(), native.input.name.clone());
            places.entry(name).or_default().push(place);
        }
    }
    places.retain(|_, places| {
        let first = &inputs[places[0]];
        // A read by kind and by key gives one definition two times.
        let mut kept: Vec<&Input> = vec![];
        places.retain(|place| {
            let input = &inputs[*place].input;
            let new = !kept.contains(&input);
            kept.push(input);
            new
        });
        let settings = without_spans(&first.input);
        places[1..].iter().any(|place| {
            let other = &inputs[*place];
            other.revision == first.revision && without_spans(&other.input) != settings
        })
    });
    places
}

/// Adds the words of the other definitions to the first one as text that is
/// not read, so an object that only they name can still be in use.
pub(crate) fn keep_mentions(inputs: &mut [Native]) {
    for places in differing(inputs).into_values() {
        let mut words = vec![];
        for place in &places[1..] {
            mentions(&inputs[*place].input, &mut words);
        }
        inputs[places[0]].input.unread.extend(words);
    }
}

fn mentions(input: &Input, out: &mut Vec<Box<str>>) {
    out.extend(input.words.values().cloned());
    out.extend(input.lists.values().flatten().cloned());
    out.extend(input.code.clone());
    out.extend(input.unread.iter().cloned());
    for part in &input.parts {
        out.extend(part.name.clone());
        mentions(part, out);
    }
}

fn without_spans(input: &Input) -> Input {
    let mut input = input.clone();
    input.span = None;
    input.parts = input.parts.iter().map(without_spans).collect();
    input
}
