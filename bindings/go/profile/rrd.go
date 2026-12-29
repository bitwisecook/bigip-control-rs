// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package profile

import "time"

// RRDDataset names a fixed device-wide round-robin database (RRD).
type RRDDataset uint32

const (
	RRDCPU         RRDDataset = iota // CPU ratio and idle time.
	RRDMemory                        // TMM memory size and use.
	RRDThroughput                    // Inbound and outbound throughput.
	RRDConnections                   // Client- and server-side connections.
)

// RRDQuery selects one AVERAGE history window. Start is exclusive and End
// inclusive. Both are positive Unix timestamps at whole-second precision.
type RRDQuery struct {
	Dataset           RRDDataset
	Start, End        time.Time
	ResolutionSeconds uint32
}

// RRDRow holds one consolidated interval. Nil marks an unknown value.
type RRDRow struct {
	Time   time.Time
	Values [2]*float64
}

// RRDSample owns a bounded history from the verified device and build.
type RRDSample struct {
	Device              DeviceIdentity
	Query               RRDQuery
	ReadStartedAt       time.Time
	Columns             [2]string
	ObservedStepSeconds *uint64 // Nil if spacing could not be established.
	Rows                []RRDRow
}
