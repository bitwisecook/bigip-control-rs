// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package adaptor

import (
	"context"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// SampleTiming reads the timing counters of the iRule. The adaptor must use the
// native REST driver. If the device changes during the read, the sample fails.
func (rule Rule) SampleTiming(ctx context.Context) (profile.TimingSample, error) {
	input := struct {
		Driver transport.ReadDriver `json:"driver"`
		Rule   string               `json:"rule"`
	}{rule.adaptor.settings(), rule.id.Name}
	var result profile.TimingSample
	err := rule.adaptor.invoke(ctx, "profile_timing_sample", input, &result)
	return result, err
}

// SampleConnections reads the two legs of the connections to a listener port.
// The adaptor must use the native iControl REST driver, and the account must
// have permission to read the connection table. If the device changes during
// the read, the sample fails.
func (adaptor Adaptor) SampleConnections(ctx context.Context, listenerPort uint16) (profile.ConnectionSample, error) {
	input := struct {
		Driver       transport.ReadDriver `json:"driver"`
		ListenerPort uint16               `json:"listener_port"`
	}{adaptor.settings(), listenerPort}
	var result struct {
		Device profile.DeviceIdentity `json:"device"`
		Table  struct {
			Connections []profile.Connection `json:"connections"`
			Warning     *string              `json:"warning"`
		} `json:"table"`
	}
	if err := adaptor.invoke(ctx, "connection_sample", input, &result); err != nil {
		return profile.ConnectionSample{}, err
	}
	return profile.ConnectionSample{
		Device: result.Device,
		Table:  profile.ConnectionTable{ListenerPort: listenerPort, Connections: result.Table.Connections, Warning: result.Table.Warning},
	}, nil
}
