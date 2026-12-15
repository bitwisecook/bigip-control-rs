// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"encoding/json"
	"fmt"
)

// Configuration is a typed desired configuration accepted by NewDesiredObject.
type Configuration interface {
	supportsKind(ObjectKind) bool
}

// PoolMemberSpec describes a backend endpoint and its optional configured name.
type PoolMemberSpec struct {
	Name    ObjectPath
	Address Endpoint
}

// MarshalJSON emits the compact unnamed or named member form accepted by the planner.
func (member PoolMemberSpec) MarshalJSON() ([]byte, error) {
	if member.Name == "" {
		return json.Marshal(member.Address)
	}
	return json.Marshal(struct {
		Name    ObjectPath `json:"name"`
		Address Endpoint   `json:"address"`
	}{member.Name, member.Address})
}

// PoolConfiguration describes the desired members and monitor policy of an LTM pool.
type PoolConfiguration struct {
	Members       []PoolMemberSpec `json:"members"`
	MonitorPolicy *MonitorPolicy   `json:"monitor_policy,omitempty"`
}

func (PoolConfiguration) supportsKind(kind ObjectKind) bool { return kind == PoolKind }

// MarshalJSON represents a pool without members as an empty list.
func (configuration PoolConfiguration) MarshalJSON() ([]byte, error) {
	type wire PoolConfiguration
	if configuration.Members == nil {
		configuration.Members = []PoolMemberSpec{}
	}
	return json.Marshal(wire(configuration))
}

// ListenerConfiguration describes a destination with optional LTM pool and rules.
type ListenerConfiguration struct {
	Destination Endpoint     `json:"destination"`
	Pool        ObjectPath   `json:"pool,omitempty"`
	Rules       []ObjectPath `json:"rules,omitempty"`
}

func (ListenerConfiguration) supportsKind(kind ObjectKind) bool {
	return kind == VirtualKind || kind == DNSServerVirtualKind
}

// MonitorConfiguration describes a TCP monitor's interval and timeout in seconds.
type MonitorConfiguration struct {
	Interval uint64 `json:"interval"`
	Timeout  uint64 `json:"timeout"`
}

func (MonitorConfiguration) supportsKind(kind ObjectKind) bool { return kind == MonitorKind }

// DNSConfiguration describes a DNS pool or Wide IP's record type.
type DNSConfiguration struct {
	RecordType string `json:"record_type"`
}

func (DNSConfiguration) supportsKind(kind ObjectKind) bool {
	return kind == DNSPoolKind || kind == WideIPKind
}

// RuleConfiguration supplies the source of a desired iRule.
type RuleConfiguration struct {
	Source string `json:"apiAnonymous"`
}

func (RuleConfiguration) supportsKind(kind ObjectKind) bool { return kind == RuleKind }

// NewDesiredObject encodes the configuration and prerequisites for the estate planner.
func NewDesiredObject(id ObjectID, configuration Configuration, requires ...ObjectID) (EstateObject, error) {
	value, err := json.Marshal(configuration)
	if err != nil {
		return EstateObject{}, fmt.Errorf("encode %s: %w", id.Name, err)
	}
	if string(value) == "null" || !configuration.supportsKind(id.Kind) {
		return EstateObject{}, fmt.Errorf("configuration does not match %s %s", id.Kind, id.Name)
	}
	return EstateObject{ID: id, Desired: value, Requires: append([]ObjectID(nil), requires...)}, nil
}

// NewObjectID constructs an estate identity from one qualified path.
func NewObjectID(authority string, kind ObjectKind, text string) (ObjectID, error) {
	path, err := ParseObjectPath(text)
	if err != nil {
		return ObjectID{}, err
	}
	return ObjectID{Authority: authority, Partition: string(path.Partition()), Kind: kind, Name: text}, nil
}
