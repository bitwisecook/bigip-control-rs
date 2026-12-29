// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import io.github.bitwisecook.bigip.adaptor.Observation;
import io.github.bitwisecook.bigip.adaptor.View;

/** An object of a kind that this version has no class for. {@link #observation} has its fields. */
public final class OtherObject extends TypedObject {
    OtherObject(View view, Observation observation) {
        super(observation.key().kind(), Access.REFER, view, observation);
    }
}
