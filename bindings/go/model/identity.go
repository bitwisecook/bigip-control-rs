// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package model

import (
	"context"
	"encoding/json"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

// ObjectKind is the kind of an object.
//
// Deprecated: a kind is text in catalogue form, such as "ltm/pool". This name
// goes in the next minor version.
type ObjectKind = string

// The kinds that a read accepted by name.
//
// Deprecated: write the kind as text, such as "ltm/pool". These names go in
// the next minor version. A family kind ends in a star and selects the record
// type from the fields.
const (
	MonitorKind ObjectKind = "ltm/monitor/tcp"
	PoolKind    ObjectKind = "ltm/pool"
	RuleKind    ObjectKind = "ltm/rule"
	VirtualKind ObjectKind = "ltm/virtual"
	DNSPoolKind ObjectKind = "gtm/pool/*"
	WideIPKind  ObjectKind = "gtm/wideip/*"
)

// ObjectID is the key of an object: its authority, its kind in catalogue form,
// such as "ltm/pool", and its name, which is usually a full path.
type ObjectID struct {
	Authority string `json:"authority"`
	Kind      string `json:"kind"`
	Name      string `json:"name"`
}

// NewObjectID makes a key from a full path.
func NewObjectID(authority string, kind string, text string) (ObjectID, error) {
	if _, err := ParseObjectPath(text); err != nil {
		return ObjectID{}, err
	}
	return ObjectID{Authority: authority, Kind: kind, Name: text}, nil
}

// ObservationState tells what one read established. Absent and VersionedAbsent
// are proof that the object does not exist. Unknown is not. No driver reports
// Absent or VersionedAbsent. Only VersionedAbsent lets a plan create the object.
type ObservationState string

const (
	Absent          ObservationState = "absent"
	VersionedAbsent ObservationState = "versioned_absent"
	Present         ObservationState = "present"
	Unknown         ObservationState = "unknown"
)

// Observation is the result of one read of an object. Present must have a
// Value. Restorable means that Value is sufficient to put the object back.
type Observation struct {
	State      ObservationState `json:"state"`
	Revision   string           `json:"revision,omitempty"`
	Owner      *string          `json:"owner,omitempty"`
	Value      json.RawMessage  `json:"value,omitempty"`
	Restorable bool             `json:"restorable"`
}

// MonitorPolicy tells BIG-IP which monitors of a pool must succeed.
type MonitorPolicy struct {
	// Mode is inherit, disabled, all_of or at_least.
	Mode string `json:"mode"`
	// Minimum is the number of monitors that must succeed in mode at_least.
	Minimum int `json:"minimum,omitempty"`
	// Monitors are the full paths of the monitors.
	Monitors []string `json:"monitors,omitempty"`
}

// ParseMonitorPolicy reads a monitor expression in tmsh syntax.
func ParseMonitorPolicy(ctx context.Context, client bigip.Client, expression string) (MonitorPolicy, error) {
	var policy MonitorPolicy
	err := client.Invoke(ctx, "monitor_policy", expression, &policy)
	return policy, err
}
