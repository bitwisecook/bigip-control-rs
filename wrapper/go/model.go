// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"fmt"
	"net/netip"
	"strings"
)

// Partition is the leading component of a qualified BIG-IP path.
type Partition string

// Folder is an absolute BIG-IP container path, including its partition.
type Folder string

// Partition returns the partition that contains the folder.
func (folder Folder) Partition() Partition {
	name, _, _ := strings.Cut(strings.TrimPrefix(string(folder), "/"), "/")
	return Partition(name)
}

// Parent returns the enclosing folder, or an empty value for a partition root.
func (folder Folder) Parent() Folder {
	index := strings.LastIndexByte(string(folder), '/')
	if index <= 0 {
		return ""
	}
	return Folder(folder[:index])
}

// Segments lists the folders below the partition, in order.
func (folder Folder) Segments() []string {
	_, suffix, nested := strings.Cut(strings.TrimPrefix(string(folder), "/"), "/")
	if !nested {
		return nil
	}
	return strings.Split(suffix, "/")
}

// ObjectPath is an absolute partition, folder and object name.
type ObjectPath string

// ParseObjectPath validates a qualified BIG-IP object path.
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

// Folder returns the containing BIG-IP folder.
func (path ObjectPath) Folder() Folder {
	index := strings.LastIndexByte(string(path), '/')
	if index <= 0 {
		return ""
	}
	return Folder(path[:index])
}

// Name returns the leaf object name.
func (path ObjectPath) Name() string {
	return string(path[strings.LastIndexByte(string(path), '/')+1:])
}

// Partition returns the leading path component.
func (path ObjectPath) Partition() Partition { return path.Folder().Partition() }

// Path returns the qualified name, or the zero ObjectPath when the authority
// supplied an unqualified name or a path outside the stated partition.
func (id ObjectID) Path() ObjectPath {
	path, err := ParseObjectPath(id.Name)
	if err != nil || path.Partition() != Partition(id.Partition) {
		return ""
	}
	return path
}

// RouteDomain is an explicit BIG-IP routing scope. A nil endpoint scope is omitted.
type RouteDomain uint32

// Endpoint is a BIG-IP IP or DNS destination. An invalid IP indicates a DNS
// address. A nil Port is omitted and an explicit zero denotes a wildcard.
type Endpoint struct {
	ip           netip.Addr
	hostname     string
	folder       Folder
	routeDomain  *RouteDomain
	port         *uint16
	portSpelling string
	source       string
}

// IP returns the native address, or an invalid address for a DNS endpoint.
func (endpoint Endpoint) IP() netip.Addr { return endpoint.ip }

// Hostname returns the DNS host, or an empty string for an IP endpoint.
func (endpoint Endpoint) Hostname() string { return endpoint.hostname }

// Folder returns the endpoint's explicit folder, if any.
func (endpoint Endpoint) Folder() Folder { return endpoint.folder }

// Partition returns the endpoint's explicit partition, if any.
func (endpoint Endpoint) Partition() Partition { return endpoint.folder.Partition() }

// RouteDomain returns the numeric scope and whether it was explicit.
func (endpoint Endpoint) RouteDomain() (RouteDomain, bool) {
	if endpoint.routeDomain == nil {
		return 0, false
	}
	return *endpoint.routeDomain, true
}

// Port returns the numeric port and whether it was explicit.
func (endpoint Endpoint) Port() (uint16, bool) {
	if endpoint.port == nil {
		return 0, false
	}
	return *endpoint.port, true
}

// PortSpelling returns the original spelling, including a wildcard.
func (endpoint Endpoint) PortSpelling() string { return endpoint.portSpelling }

// String returns the endpoint's input spelling.
func (endpoint Endpoint) String() string { return endpoint.source }

// MarshalJSON writes the BIG-IP endpoint spelling used by estate configuration.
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

// ParseEndpoint reads BIG-IP endpoint syntax using the shared model parser.
func (client Client) ParseEndpoint(ctx context.Context, source string) (Endpoint, error) {
	var fields endpointFields
	if err := client.Invoke(ctx, "endpoint_parse", source, &fields); err != nil {
		return Endpoint{}, err
	}
	return fields.endpoint(source)
}

func (client Client) parseEndpoints(ctx context.Context, sources []string) ([]Endpoint, error) {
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
