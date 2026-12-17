// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"net/netip"
)

// ConnectionEndpoint is an IP address. RouteDomain and Port are nil if the
// device did not report them.
type ConnectionEndpoint struct {
	IP          netip.Addr   `json:"ip"`
	RouteDomain *RouteDomain `json:"route_domain"`
	Port        *uint16      `json:"port"`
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

// SampleConnections reads the two legs of the connections to a listener port.
// The adaptor must use the native iControl REST driver, and the account must
// have permission to read the connection table. If the device changes during
// the read, the sample fails.
func (adaptor Adaptor) SampleConnections(ctx context.Context, listenerPort uint16) (ConnectionSample, error) {
	input := struct {
		Driver       ReadDriver `json:"driver"`
		ListenerPort uint16     `json:"listener_port"`
	}{adaptor.settings(), listenerPort}
	var result struct {
		Device DeviceIdentity `json:"device"`
		Table  struct {
			Connections []Connection `json:"connections"`
			Warning     *string      `json:"warning"`
		} `json:"table"`
	}
	if err := adaptor.invoke(ctx, "connection_sample", input, &result); err != nil {
		return ConnectionSample{}, err
	}
	return ConnectionSample{
		Device: result.Device,
		Table:  ConnectionTable{listenerPort, result.Table.Connections, result.Table.Warning},
	}, nil
}
