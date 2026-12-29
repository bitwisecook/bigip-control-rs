// SPDX-License-Identifier: MIT

package profile

import (
	"net/netip"
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

// ConnectionEndpoint is an IP address. RouteDomain and Port are nil if the
// device did not report them.
type ConnectionEndpoint struct {
	IP          netip.Addr         `json:"ip"`
	RouteDomain *model.RouteDomain `json:"route_domain"`
	Port        *uint16            `json:"port"`
}

// LegCounters are the traffic counters of one leg. The device is the receiver
// of BytesReceived and the sender of BytesSent. A nil counter is one that the
// device did not report.
type LegCounters struct {
	BytesReceived   *uint64 `json:"bytes_received,string"`
	BytesSent       *uint64 `json:"bytes_sent,string"`
	PacketsReceived *uint64 `json:"packets_received,string"`
	PacketsSent     *uint64 `json:"packets_sent,string"`
}

// Connection is one client flow. Appliance and Origin are nil if the flow has
// no server side.
type Connection struct {
	Client      ConnectionEndpoint  `json:"client"`
	Listener    ConnectionEndpoint  `json:"listener"`
	Appliance   *ConnectionEndpoint `json:"appliance"`
	Origin      *ConnectionEndpoint `json:"origin"`
	ClientLeg   LegCounters         `json:"client_leg"`
	OriginLeg   LegCounters         `json:"origin_leg"`
	IPProtocol  *uint8              `json:"ip_protocol"`
	IdleSeconds *uint64             `json:"idle_seconds,string"`
	Slot        *string             `json:"slot"`
	TMM         *uint64             `json:"tmm,string"`
}

// ConnectionTable is the set of connections to one listener port. Warning is
// the text of a warning from the device.
type ConnectionTable struct {
	ListenerPort uint16
	Connections  []Connection
	Warning      *string
}

// ConnectionSample is a connection table and the device that it came from.
type ConnectionSample struct {
	Device DeviceIdentity
	Table  ConnectionTable
}

// ConnectionEnd identifies the endpoint that an observation filters.
type ConnectionEnd uint32

const (
	Client ConnectionEnd = iota
	Listener
	TranslatedSource
	Origin
)

// EndpointMatch selects an address, port, or both. Leave IP at its zero value
// for a port-only match. RouteDomain can be set only with an IP.
type EndpointMatch struct {
	IP          netip.Addr
	RouteDomain *model.RouteDomain
	Port        *uint16
}

// ConnectionLookup is a conjunction of endpoint selectors and a positive row
// budget. Every returned connection must match all the selectors.
type ConnectionLookup struct {
	Endpoints map[ConnectionEnd]EndpointMatch
	MaxRows   int
}

// ConnectionLookupSample contains the observations and their exact query
// scope. ReadStartedAt is the host read time in UTC, or nil if unavailable.
type ConnectionLookupSample struct {
	Device        DeviceIdentity
	Query         ConnectionLookup
	ReadStartedAt *time.Time
	Connections   []Connection
	Warning       *string
}
