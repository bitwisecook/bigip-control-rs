// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package objects

import (
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

// Endpoint returns the address and the port of the member. If the source gives
// no address, it is the address in the name of the member. It returns an error
// for a member with the name of a host, whose address the source does not give.
// Port zero is every port.
func (o LTMPoolMembers) Endpoint() (model.Destination, error) {
	if o.facts == nil {
		return model.Destination{}, noObject()
	}
	address, port, ok := native.Part{Name: o.Name(), Observation: o.facts}.PoolMemberEndpoint()
	if !address.IsValid() || !ok {
		return model.Destination{}, invalid("bigip.view.not-provided", o.String()+": the source does not give its address and its port")
	}
	endpoint := model.NewDestination(address.Addr, port)
	if domain, ok := address.RouteDomain(); ok {
		endpoint = endpoint.In(domain)
	}
	return endpoint, nil
}
