// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"net/netip"
)

// ConnectionEndpoint holds a native IP address and optional route domain and port.
type ConnectionEndpoint struct {
	IP          netip.Addr   `json:"ip"`
	RouteDomain *RouteDomain `json:"route_domain"`
	Port        *uint16      `json:"port"`
}

// LegCounters are traffic counters relative to the appliance on each leg.
type LegCounters struct {
	BytesReceived   *uint64 `json:"bytes_received,string"`
	BytesSent       *uint64 `json:"bytes_sent,string"`
	PacketsReceived *uint64 `json:"packets_received,string"`
	PacketsSent     *uint64 `json:"packets_sent,string"`
}

// Connection is one client-side flow and its optional origin-side endpoints.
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

// ConnectionTable is the set of connections to one listener port.
type ConnectionTable struct {
	ListenerPort uint16
	Connections  []Connection
	Warning      *string
}

// ConnectionSample binds a table to the appliance verified around the read.
type ConnectionSample struct {
	Device DeviceIdentity
	Table  ConnectionTable
}

// SampleConnections reads both legs of connections to a listener port.
// The adaptor must use a native iControl REST driver with permission to read
// the connection table. A change of device during the read fails the sample.
func (adaptor Adaptor) SampleConnections(ctx context.Context, listenerPort uint16) (ConnectionSample, error) {
	input := struct {
		Driver       ReadDriver `json:"driver"`
		ListenerPort uint16     `json:"listener_port"`
	}{adaptor.driver, listenerPort}
	var result struct {
		Device DeviceIdentity `json:"device"`
		Table  struct {
			Connections []Connection `json:"connections"`
			Warning     *string      `json:"warning"`
		} `json:"table"`
	}
	if err := adaptor.client.Invoke(ctx, "connection_sample", input, &result); err != nil {
		return ConnectionSample{}, err
	}
	return ConnectionSample{
		Device: result.Device,
		Table:  ConnectionTable{listenerPort, result.Table.Connections, result.Table.Warning},
	}, nil
}
