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

// RRDOrigin identifies the physical source and boot of an archive.
type RRDOrigin struct {
	Authority string
	Device    DeviceIdentity
	BootID    string
}

// RRDArchiveRequest selects one original database file and its byte ceiling.
type RRDArchiveRequest struct {
	Dataset  RRDDataset
	MaxBytes int
}

// RRDConsistency records how the provider captured a consistent image.
type RRDConsistency uint32

const (
	RRDUnverified RRDConsistency = iota
	RRDImmutableSnapshot
	RRDCoordinatedRead
)

// RRDReceipt is the evidence for the original bytes copied by the provider.
type RRDReceipt struct {
	Origin      RRDOrigin
	Dataset     RRDDataset
	Consistency RRDConsistency
	Length      int
	SHA256      [32]byte
}

// RRDArchive owns the original file bytes and their verified receipt.
type RRDArchive struct {
	Receipt RRDReceipt
	Bytes   []byte
}
