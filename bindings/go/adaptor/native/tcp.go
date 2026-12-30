// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package native

import (
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

// TCPTuple is the exact client-side peer and listener. Requests specify a
// route domain on both endpoints, including an explicit zero for domain zero.
type TCPTuple struct {
	Client   model.Destination
	Listener model.Destination
}

// TCPOwnerScope is the reviewed floating group, local CM device and complete
// member set. Names are full paths.
type TCPOwnerScope struct {
	Group   model.ObjectPath
	Local   model.ObjectPath
	Members []model.ObjectPath
}

// TCPListenerScope is the reviewed LTM virtual server and virtual address.
// A nil Owner selects the system local-only traffic group.
type TCPListenerScope struct {
	VirtualServer  model.ObjectPath
	VirtualAddress model.ObjectPath
	Owner          *TCPOwnerScope
}

// TCPMatch is the coverage of the exact native query.
type TCPMatch uint32

const (
	TCPAbsent TCPMatch = iota + 1
	TCPUnique
	TCPAmbiguous
)

// TCPConnection is the exact client tuple and any reported server-side legs.
type TCPConnection struct {
	ClientSide       TCPTuple
	TranslatedSource *model.Destination
	Origin           *model.Destination
}

// TCPSample owns the observation. Connection is present only for TCPUnique.
type TCPSample struct {
	Device     profile.DeviceIdentity
	Query      TCPTuple
	ObservedAt time.Time
	Match      TCPMatch
	Count      uint64
	Connection *TCPConnection
}
