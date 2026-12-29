// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"context"
	"encoding/json"
	"net/netip"
	"time"
	"unsafe"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

// PersistenceScope determines which endpoint the persistence count matches.
type PersistenceScope string

const (
	PersistenceByClient     PersistenceScope = "client"
	PersistenceByNode       PersistenceScope = "node"
	PersistenceByPoolMember PersistenceScope = "pool_member"
)

// PersistenceQuery selects records by client, node or exact pool member.
type PersistenceQuery struct {
	scope   PersistenceScope
	address model.Address
	pool    string
	port    uint16
}

// ClientPersistence matches a client address.
func ClientPersistence(address model.Address) PersistenceQuery {
	return PersistenceQuery{scope: PersistenceByClient, address: address}
}

// NodePersistence matches a node address.
func NodePersistence(address model.Address) PersistenceQuery {
	return PersistenceQuery{scope: PersistenceByNode, address: address}
}

// PoolMemberPersistence matches a member of a fully qualified pool.
func PoolMemberPersistence(pool string, address model.Address, port uint16) PersistenceQuery {
	return PersistenceQuery{scope: PersistenceByPoolMember, pool: pool, address: address, port: port}
}

// Scope returns the kind of endpoint being matched.
func (query PersistenceQuery) Scope() PersistenceScope { return query.scope }

// Address returns the scoped client, node or pool-member address.
func (query PersistenceQuery) Address() model.Address { return query.address }

// PoolMember returns the pool path and port for a pool-member query.
func (query PersistenceQuery) PoolMember() (string, uint16, bool) {
	return query.pool, query.port, query.scope == PersistenceByPoolMember
}

type persistenceQueryWire struct {
	Scope   PersistenceScope `json:"by"`
	Address struct {
		IP          netip.Addr         `json:"ip"`
		RouteDomain *model.RouteDomain `json:"route_domain,omitempty"`
	} `json:"address"`
	Pool string `json:"pool,omitempty"`
	Port uint16 `json:"port,omitempty"`
}

func (query PersistenceQuery) wire() (persistenceQueryWire, error) {
	var wire persistenceQueryWire
	if !query.address.IsValid() || query.address.Zone() != "" {
		return wire, argumentError("a persistence query needs a valid address with a BIG-IP route domain instead of an IP zone")
	}
	if query.scope == PersistenceByPoolMember && (query.pool == "" || query.port == 0) {
		return wire, argumentError("a persistence member query needs a pool path and a nonzero port")
	}
	wire.Scope, wire.Pool, wire.Port = query.scope, query.pool, query.port
	wire.Address.IP = query.address.Addr
	if domain, ok := query.address.RouteDomain(); ok {
		wire.Address.RouteDomain = &domain
	}
	return wire, nil
}

func (wire persistenceQueryWire) query() PersistenceQuery {
	address := model.NewAddress(wire.Address.IP)
	if wire.Address.RouteDomain != nil {
		address = address.In(*wire.Address.RouteDomain)
	}
	return PersistenceQuery{scope: wire.Scope, address: address, pool: wire.Pool, port: wire.Port}
}

// PersistenceCount is an attributable count of complete persistence records.
type PersistenceCount struct {
	Device        profile.DeviceIdentity
	Query         PersistenceQuery
	ReadStartedAt time.Time
	Records       uint64
}

// PersistenceCount reads the selected count through the protected tmsh driver.
// It honours ctx and returns no native persistence keys or rows.
func (device *Device) PersistenceCount(ctx context.Context, query PersistenceQuery) (PersistenceCount, error) {
	wire, err := query.wire()
	if err != nil {
		return PersistenceCount{}, err
	}
	payload, err := json.Marshal(wire)
	if err != nil {
		return PersistenceCount{}, err
	}
	ptr, ok := device.h.use()
	if !ok {
		return PersistenceCount{}, closedError("device")
	}
	args := &memory{}
	text := args.text(string(payload), "persistence query")
	result, err := wait(ctx, []*handle{device.h}, args,
		func(call *C.bigip_call, out *unsafe.Pointer, problem **C.bigip_error) C.bigip_result {
			return C.bigip_device_persistence_count((*C.bigip_device)(ptr), text, call, (**C.char)(unsafe.Pointer(out)), problem)
		})
	if err != nil {
		return PersistenceCount{}, err
	}
	raw := (*C.char)(result)
	defer C.bigip_text_free(raw)
	var decoded struct {
		Device    profile.DeviceIdentity `json:"device"`
		Query     persistenceQueryWire   `json:"query"`
		Timestamp *struct {
			Seconds     int64  `json:"secs_since_epoch"`
			Nanoseconds uint32 `json:"nanos_since_epoch"`
		} `json:"read_started_at"`
		Records *uint64 `json:"records"`
	}
	if err := json.Unmarshal([]byte(goText(raw)), &decoded); err != nil ||
		decoded.Query.query() != query || decoded.Timestamp == nil || decoded.Timestamp.Nanoseconds >= 1e9 ||
		decoded.Device.Member == "" || decoded.Records == nil {
		return PersistenceCount{}, &bigip.Error{Code: "bigip.go.fault", Class: bigip.ClassInternal, Message: "the library returned an incomplete persistence count"}
	}
	return PersistenceCount{
		Device:        decoded.Device,
		Query:         query,
		ReadStartedAt: time.Unix(decoded.Timestamp.Seconds, int64(decoded.Timestamp.Nanoseconds)).UTC(),
		Records:       *decoded.Records,
	}, nil
}
