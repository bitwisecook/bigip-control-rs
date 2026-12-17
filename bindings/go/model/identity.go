// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package model

import (
	"context"
	"encoding/json"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

// ObjectKind is the kind of an object in an estate.
type ObjectKind string

const (
	MonitorKind          ObjectKind = "monitor"
	PoolKind             ObjectKind = "pool"
	RuleKind             ObjectKind = "rule"
	VirtualKind          ObjectKind = "virtual"
	ProfileKind          ObjectKind = "profile"
	FirewallPolicyKind   ObjectKind = "firewall_policy"
	WAFPolicyKind        ObjectKind = "waf_policy"
	DNSServerVirtualKind ObjectKind = "dns_server_virtual"
	DNSPoolKind          ObjectKind = "dns_pool"
	WideIPKind           ObjectKind = "wide_ip"
)

// ObjectID identifies an object in an estate. Name is usually a full path.
type ObjectID struct {
	Authority string     `json:"authority"`
	Partition string     `json:"partition"`
	Kind      ObjectKind `json:"kind"`
	Name      string     `json:"name"`
}

// NewObjectID makes an estate identity from a full path. The partition comes
// from the path.
func NewObjectID(authority string, kind ObjectKind, text string) (ObjectID, error) {
	path, err := ParseObjectPath(text)
	if err != nil {
		return ObjectID{}, err
	}
	return ObjectID{Authority: authority, Partition: string(path.Partition()), Kind: kind, Name: text}, nil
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
