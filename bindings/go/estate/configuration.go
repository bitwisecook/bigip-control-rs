// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package estate

import (
	"encoding/json"
	"fmt"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

// Configuration is the necessary configuration of one kind of object. Give it
// to NewDesiredObject.
type Configuration interface {
	supportsKind(model.ObjectKind) bool
}

// PoolMemberSpec is an endpoint of a pool. If Name is empty, the member has no
// configured name of its own. The drivers read members as endpoints, so a
// preview with drivers blocks a pool that has a member with a Name.
type PoolMemberSpec struct {
	Name    model.ObjectPath
	Address model.Endpoint
}

// MarshalJSON writes only the endpoint for a member that has no name.
func (member PoolMemberSpec) MarshalJSON() ([]byte, error) {
	if member.Name == "" {
		return json.Marshal(member.Address)
	}
	return json.Marshal(struct {
		Name    model.ObjectPath `json:"name"`
		Address model.Endpoint   `json:"address"`
	}{member.Name, member.Address})
}

// PoolConfiguration is the necessary configuration of an LTM pool.
type PoolConfiguration struct {
	Members       []PoolMemberSpec     `json:"members"`
	MonitorPolicy *model.MonitorPolicy `json:"monitor_policy,omitempty"`
}

func (PoolConfiguration) supportsKind(kind model.ObjectKind) bool { return kind == model.PoolKind }

// MarshalJSON writes an empty list, not null, for a pool without members.
func (configuration PoolConfiguration) MarshalJSON() ([]byte, error) {
	type wire PoolConfiguration
	if configuration.Members == nil {
		configuration.Members = []PoolMemberSpec{}
	}
	return json.Marshal(wire(configuration))
}

// ListenerConfiguration is the necessary configuration of a virtual server. The
// pool and the rules are optional.
type ListenerConfiguration struct {
	Destination model.Endpoint     `json:"destination"`
	Pool        model.ObjectPath   `json:"pool,omitempty"`
	Rules       []model.ObjectPath `json:"rules,omitempty"`
}

func (ListenerConfiguration) supportsKind(kind model.ObjectKind) bool {
	return kind == model.VirtualKind || kind == model.DNSServerVirtualKind
}

// MonitorConfiguration is the timing of a TCP monitor, in seconds.
type MonitorConfiguration struct {
	Interval uint64 `json:"interval"`
	Timeout  uint64 `json:"timeout"`
}

func (MonitorConfiguration) supportsKind(kind model.ObjectKind) bool {
	return kind == model.MonitorKind
}

// DNSConfiguration is the record type of a DNS pool or a wide IP.
type DNSConfiguration struct {
	RecordType string `json:"record_type"`
}

func (DNSConfiguration) supportsKind(kind model.ObjectKind) bool {
	return kind == model.DNSPoolKind || kind == model.WideIPKind
}

// RuleConfiguration is the source code of an iRule.
type RuleConfiguration struct {
	Source string `json:"apiAnonymous"`
}

func (RuleConfiguration) supportsKind(kind model.ObjectKind) bool { return kind == model.RuleKind }

// NewDesiredObject makes an estate object from its configuration and the
// objects that it depends on. It rejects a configuration for another kind.
func NewDesiredObject(id model.ObjectID, configuration Configuration, requires ...model.ObjectID) (EstateObject, error) {
	value, err := json.Marshal(configuration)
	if err != nil {
		return EstateObject{}, fmt.Errorf("encode %s: %w", id.Name, err)
	}
	if string(value) == "null" || !configuration.supportsKind(id.Kind) {
		return EstateObject{}, fmt.Errorf("configuration does not match %s %s", id.Kind, id.Name)
	}
	return EstateObject{ID: id, Desired: value, Requires: append([]model.ObjectID(nil), requires...)}, nil
}
