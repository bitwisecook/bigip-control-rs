// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package model has the values of BIG-IP configuration: paths, addresses,
// endpoints and the identities of objects. A [View] holds the objects of one
// load, with typed LTM objects such as [LtmVirtual] and [LtmPool], and a
// [Draft] plans changes to them.
//
// The model is one package, because kinds link to each other in cycles.
package model

import (
	"context"
	"encoding/json"
	"fmt"
	"net/netip"
	"strings"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

// Partition is the first component of a full BIG-IP path, without slashes.
type Partition string

// Folder is the full path of a BIG-IP folder. It includes the partition.
type Folder string

// Partition returns the partition that contains the folder.
func (folder Folder) Partition() Partition {
	name, _, _ := strings.Cut(strings.TrimPrefix(string(folder), "/"), "/")
	return Partition(name)
}

// Parent returns the folder that contains this one, or an empty value for a
// partition.
func (folder Folder) Parent() Folder {
	index := strings.LastIndexByte(string(folder), '/')
	if index <= 0 {
		return ""
	}
	return Folder(folder[:index])
}

// Segments lists the folder names below the partition, in order.
func (folder Folder) Segments() []string {
	_, suffix, nested := strings.Cut(strings.TrimPrefix(string(folder), "/"), "/")
	if !nested {
		return nil
	}
	return strings.Split(suffix, "/")
}

// ObjectPath is the full path of an object: partition, folders and name.
type ObjectPath string

// ParseObjectPath reads a full path. It rejects empty segments, "." and "..".
func ParseObjectPath(text string) (ObjectPath, error) {
	suffix, absolute := strings.CutPrefix(text, "/")
	parts := strings.Split(suffix, "/")
	if !absolute || len(parts) < 2 {
		return "", fmt.Errorf("expected a qualified BIG-IP object path: %q", text)
	}
	for _, part := range parts {
		if part == "" || part == "." || part == ".." {
			return "", fmt.Errorf("invalid BIG-IP object path: %q", text)
		}
	}
	return ObjectPath(text), nil
}

// Folder returns the folder that contains the object.
func (path ObjectPath) Folder() Folder {
	index := strings.LastIndexByte(string(path), '/')
	if index <= 0 {
		return ""
	}
	return Folder(path[:index])
}

// Name returns the last component of the path.
func (path ObjectPath) Name() string {
	return string(path[strings.LastIndexByte(string(path), '/')+1:])
}

func (path ObjectPath) Partition() Partition { return path.Folder().Partition() }

// Path returns the full name. It returns an empty path if the name is not a
// full path.
func (id ObjectID) Path() ObjectPath {
	path, err := ParseObjectPath(id.Name)
	if err != nil {
		return ""
	}
	return path
}

// Partition returns the first folder of the name, or an empty partition if
// the name is not a full path.
func (id ObjectID) Partition() Partition {
	if path := id.Path(); path != "" {
		return path.Partition()
	}
	return ""
}

// RouteDomain is the number of a BIG-IP route domain.
type RouteDomain uint32

// Endpoint is a BIG-IP address with an optional port. It can be an IP address
// or a DNS name. Make one with ParseEndpoint.
type Endpoint struct {
	ip           netip.Addr
	hostname     string
	folder       Folder
	routeDomain  *RouteDomain
	port         *uint16
	portSpelling string
	source       string
}

// IP returns the address. For a DNS name, the address is not valid.
func (endpoint Endpoint) IP() netip.Addr { return endpoint.ip }

// Hostname returns the DNS name, or an empty string for an IP address.
func (endpoint Endpoint) Hostname() string { return endpoint.hostname }

// Folder returns the folder in the text of the endpoint, or an empty value.
func (endpoint Endpoint) Folder() Folder { return endpoint.folder }

// Partition returns the partition in the text of the endpoint, or an empty
// value.
func (endpoint Endpoint) Partition() Partition { return endpoint.folder.Partition() }

// RouteDomain returns the route domain. The second result is false if the text
// had none.
func (endpoint Endpoint) RouteDomain() (RouteDomain, bool) {
	if endpoint.routeDomain == nil {
		return 0, false
	}
	return *endpoint.routeDomain, true
}

// Port returns the port, and zero matches all ports. The second result is false
// if the text had no port.
func (endpoint Endpoint) Port() (uint16, bool) {
	if endpoint.port == nil {
		return 0, false
	}
	return *endpoint.port, true
}

// PortSpelling returns the port as the text had it, such as "any".
func (endpoint Endpoint) PortSpelling() string { return endpoint.portSpelling }

// EndpointKey has the parts of an [Endpoint] that make it equal to another. It
// is comparable, so it can be the key of a map. Get one from [Endpoint.Key].
type EndpointKey struct {
	ip                      netip.Addr
	hostname                string
	folder                  Folder
	routeDomain             RouteDomain
	port                    uint16
	hasRouteDomain, hasPort bool
}

// Key returns the folder, the address, the route domain and the port number.
// The spelling is not in it. No route domain is not route domain 0. Do not
// compare two endpoints with ==, because that also compares how they were made.
func (endpoint Endpoint) Key() EndpointKey {
	key := EndpointKey{ip: endpoint.ip, hostname: endpoint.hostname, folder: endpoint.folder}
	key.routeDomain, key.hasRouteDomain = endpoint.RouteDomain()
	key.port, key.hasPort = endpoint.Port()
	return key
}

// Equal reports whether the two endpoints have the same [Endpoint.Key].
func (endpoint Endpoint) Equal(other Endpoint) bool { return endpoint.Key() == other.Key() }

// String returns the text that ParseEndpoint read.
func (endpoint Endpoint) String() string { return endpoint.source }

// MarshalJSON writes the text of the endpoint.
func (endpoint Endpoint) MarshalJSON() ([]byte, error) {
	if endpoint.source == "" {
		return nil, fmt.Errorf("endpoint must be constructed with ParseEndpoint")
	}
	return json.Marshal(endpoint.source)
}

type endpointFields struct {
	Address      string       `json:"address"`
	Family       *int         `json:"family"`
	Folder       Folder       `json:"folder"`
	RouteDomain  *RouteDomain `json:"route_domain"`
	Port         *uint16      `json:"port"`
	PortSpelling string       `json:"port_spelling"`
}

func (fields endpointFields) endpoint(source string) (Endpoint, error) {
	value := Endpoint{
		folder: fields.Folder, routeDomain: fields.RouteDomain, port: fields.Port,
		portSpelling: fields.PortSpelling, source: source,
	}
	if fields.Family == nil {
		value.hostname = fields.Address
		return value, nil
	}
	ip, err := netip.ParseAddr(fields.Address)
	value.ip = ip
	return value, err
}

// ParseEndpoint reads the BIG-IP syntax for an address and port. The bridge
// parses the text, so that all languages accept the same syntax.
func ParseEndpoint(ctx context.Context, client bigip.Client, source string) (Endpoint, error) {
	var fields endpointFields
	if err := client.Invoke(ctx, "endpoint_parse", source, &fields); err != nil {
		return Endpoint{}, err
	}
	return fields.endpoint(source)
}

// ParseEndpoints reads many endpoints with one call of the bridge. It returns
// nil for no sources.
func ParseEndpoints(ctx context.Context, client bigip.Client, sources []string) ([]Endpoint, error) {
	if len(sources) == 0 {
		return nil, nil
	}
	var fields []endpointFields
	if err := client.Invoke(ctx, "endpoint_parse", sources, &fields); err != nil {
		return nil, err
	}
	if len(fields) != len(sources) {
		return nil, fmt.Errorf("endpoint parser returned %d results for %d values", len(fields), len(sources))
	}
	endpoints := make([]Endpoint, len(sources))
	for i, field := range fields {
		var err error
		endpoints[i], err = field.endpoint(sources[i])
		if err != nil {
			return nil, err
		}
	}
	return endpoints, nil
}
