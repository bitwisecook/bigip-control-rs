// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package model

import (
	"cmp"
	"encoding/json"
	"errors"
	"fmt"
	"net/netip"
	"strconv"
	"strings"
)

// scope is a route domain number plus one. Zero means that the text had no
// route domain.
type scope uint64

func (s scope) number() (RouteDomain, bool) {
	if s == 0 {
		return 0, false
	}
	return RouteDomain(s - 1), true
}

func (s scope) String() string {
	if s == 0 {
		return ""
	}
	return "%" + strconv.FormatUint(uint64(s-1), 10)
}

// Address is an IP address in a route domain. It embeds the plain address, so
// prefix.Contains(address.Addr) works. Two addresses are equal only if the
// address and the route domain are equal.
type Address struct {
	netip.Addr
	scope scope
}

// NewAddress returns an address with no route domain of its own. BIG-IP uses
// the default route domain of the partition for such an address.
func NewAddress(ip netip.Addr) Address { return Address{Addr: ip} }

// In returns the same address in a route domain.
func (address Address) In(domain RouteDomain) Address {
	address.scope = scope(domain) + 1
	return address
}

// RouteDomain returns the route domain. The second result is false if the
// address has none of its own.
func (address Address) RouteDomain() (RouteDomain, bool) { return address.scope.number() }

// String returns the BIG-IP form, such as 10.0.0.1%5.
func (address Address) String() string {
	if !address.IsValid() {
		return ""
	}
	return address.Addr.String() + address.scope.String()
}

// ParseAddress reads the form that String writes. The words any and any6 are
// the addresses 0.0.0.0 and ::.
func ParseAddress(text string) (Address, error) {
	ip, domain, scoped := strings.Cut(text, "%")
	switch ip {
	case "any":
		ip = "0.0.0.0"
	case "any6":
		ip = "::"
	}
	plain, err := netip.ParseAddr(ip)
	if err != nil {
		return Address{}, err
	}
	address := NewAddress(plain)
	if scoped {
		number, err := strconv.ParseUint(domain, 10, 32)
		if err != nil {
			return Address{}, fmt.Errorf("%q has no valid route domain", text)
		}
		address = address.In(RouteDomain(number))
	}
	return address, nil
}

// Compare orders by address and then by route domain.
func (address Address) Compare(other Address) int {
	return cmp.Or(address.Addr.Compare(other.Addr), cmp.Compare(address.scope, other.scope))
}

// Less reports if the address sorts before another one.
func (address Address) Less(other Address) bool { return address.Compare(other) < 0 }

// The embedded type also has these methods, but they ignore the route domain.
// The methods below replace them.

// AppendTo appends the form that String writes.
func (address Address) AppendTo(b []byte) []byte { return append(b, address.String()...) }

// AppendText appends the form that String writes.
func (address Address) AppendText(b []byte) ([]byte, error) { return address.AppendTo(b), nil }

// AppendBinary appends the form that String writes.
func (address Address) AppendBinary(b []byte) ([]byte, error) { return address.AppendTo(b), nil }

// MarshalText returns the form that String writes.
func (address Address) MarshalText() ([]byte, error) { return address.AppendTo(nil), nil }

// MarshalBinary returns the form that String writes.
func (address Address) MarshalBinary() ([]byte, error) { return address.MarshalText() }

// UnmarshalText reads the form that String writes.
func (address *Address) UnmarshalText(text []byte) error {
	if len(text) == 0 {
		*address = Address{}
		return nil
	}
	parsed, err := ParseAddress(string(text))
	if err == nil {
		*address = parsed
	}
	return err
}

// UnmarshalBinary reads the form that String writes.
func (address *Address) UnmarshalBinary(text []byte) error { return address.UnmarshalText(text) }

// Destination is an address and port in a route domain. It embeds the plain
// pair, so destination.Addr() and destination.Port() work. Port zero matches
// all ports.
type Destination struct {
	netip.AddrPort
	scope scope
}

// NewDestination returns a destination with no route domain of its own. BIG-IP
// uses the default route domain of the partition for such a destination.
func NewDestination(ip netip.Addr, port uint16) Destination {
	return Destination{AddrPort: netip.AddrPortFrom(ip, port)}
}

// In returns the same destination in a route domain.
func (destination Destination) In(domain RouteDomain) Destination {
	destination.scope = scope(domain) + 1
	return destination
}

// RouteDomain returns the route domain. The second result is false if the
// destination has none of its own.
func (destination Destination) RouteDomain() (RouteDomain, bool) { return destination.scope.number() }

// Address returns the address without the port.
func (destination Destination) Address() Address {
	return Address{Addr: destination.Addr(), scope: destination.scope}
}

// String returns the BIG-IP form, such as 10.0.0.1%5:443 or 2001:db8::1.443.
// The port of an IPv6 address follows a full stop.
func (destination Destination) String() string {
	if !destination.IsValid() {
		return ""
	}
	separator := ":"
	if destination.Addr().Is6() {
		separator = "."
	}
	return destination.Address().String() + separator + strconv.Itoa(int(destination.Port()))
}

// ParseDestination reads the form that String writes.
func ParseDestination(text string) (Destination, error) {
	index := strings.LastIndexByte(text, ':')
	if strings.Count(text, ":") > 1 {
		index = strings.LastIndexByte(text, '.')
	}
	if index < 0 {
		return Destination{}, fmt.Errorf("%q has no port", text)
	}
	address, err := ParseAddress(text[:index])
	if err != nil {
		return Destination{}, err
	}
	port, err := strconv.ParseUint(text[index+1:], 10, 16)
	if err != nil {
		return Destination{}, fmt.Errorf("%q has no valid port", text)
	}
	return Destination{AddrPort: netip.AddrPortFrom(address.Addr, uint16(port)), scope: address.scope}, nil
}

// Compare orders by address, port and then route domain.
func (destination Destination) Compare(other Destination) int {
	return cmp.Or(
		destination.Addr().Compare(other.Addr()),
		cmp.Compare(destination.Port(), other.Port()),
		cmp.Compare(destination.scope, other.scope),
	)
}

// AppendTo appends the form that String writes.
func (destination Destination) AppendTo(b []byte) []byte { return append(b, destination.String()...) }

// AppendText appends the form that String writes.
func (destination Destination) AppendText(b []byte) ([]byte, error) {
	return destination.AppendTo(b), nil
}

// AppendBinary appends the form that String writes.
func (destination Destination) AppendBinary(b []byte) ([]byte, error) {
	return destination.AppendTo(b), nil
}

// MarshalText returns the form that String writes.
func (destination Destination) MarshalText() ([]byte, error) { return destination.AppendTo(nil), nil }

// MarshalBinary returns the form that String writes.
func (destination Destination) MarshalBinary() ([]byte, error) { return destination.MarshalText() }

// UnmarshalText reads the form that String writes.
func (destination *Destination) UnmarshalText(text []byte) error {
	if len(text) == 0 {
		*destination = Destination{}
		return nil
	}
	parsed, err := ParseDestination(string(text))
	if err == nil {
		*destination = parsed
	}
	return err
}

// UnmarshalBinary reads the form that String writes.
func (destination *Destination) UnmarshalBinary(text []byte) error {
	return destination.UnmarshalText(text)
}

// ProbeTarget is where a monitor sends its probes, such as *:80 or 192.0.2.5:*.
// Compare two targets with ==.
type ProbeTarget struct {
	// Address is not valid if the target has the address of the member or the
	// node that uses the monitor.
	Address Address
	// Port is valid only if HasPort is true. Without it, the target has the port
	// of the member.
	Port    uint16
	HasPort bool
	// Bare tells that the text has no port, such as * for a monitor of the type
	// icmp.
	Bare bool
}

// ParseProbeTarget reads the text of a target.
func ParseProbeTarget(text string) (ProbeTarget, error) {
	bad := func(err error) (ProbeTarget, error) {
		return ProbeTarget{}, fmt.Errorf("%q is not the destination of a monitor: %w", text, err)
	}
	leaf := text[strings.LastIndexByte(text, '/')+1:]
	var target ProbeTarget
	if leaf == "*" {
		target.Bare = true
		return target, nil
	}
	if address, err := ParseAddress(leaf); err == nil {
		return ProbeTarget{Address: address, Bare: true}, nil
	}
	separator := byte(':')
	if strings.HasPrefix(leaf, "*.") || strings.Count(leaf, ":") > 1 {
		separator = '.'
	}
	index := strings.LastIndexByte(leaf, separator)
	if index < 0 {
		return bad(errors.New("it has no port"))
	}
	host, port := leaf[:index], leaf[index+1:]
	if host != "*" {
		address, err := ParseAddress(host)
		if err != nil {
			return bad(err)
		}
		target.Address = address
	}
	if port != "*" {
		number, err := strconv.ParseUint(port, 10, 16)
		if err != nil {
			return bad(err)
		}
		target.Port, target.HasPort = uint16(number), true
	}
	return target, nil
}

// String returns the text of BIG-IP.
func (target ProbeTarget) String() string {
	host, separator, port := "*", ":", "*"
	if target.Address.IsValid() {
		host = target.Address.String()
		if target.Address.Is6() {
			separator = "."
		}
	}
	if target.Bare {
		return host
	}
	if target.HasPort {
		port = strconv.Itoa(int(target.Port))
	}
	return host + separator + port
}

// Network is an address and the number of its fixed bits, such as
// 10.0.0.0%5/8. It keeps the bits of a host. Compare two networks with ==.
type Network struct {
	Address Address
	// Bits is the length of the prefix.
	Bits int
	// Bare tells that the text has no length, such as 10.0.0.1 or any. BIG-IP
	// keeps 10.0.0.1 and 10.0.0.1/32 as two entries of a list, so they are not
	// equal.
	Bare bool
}

// ParseNetwork reads the text of a network. A text without a length is one
// address, and any is every address.
func ParseNetwork(text string) (Network, error) {
	plain, length, found := strings.Cut(text, "/")
	address, err := ParseAddress(plain)
	if err != nil {
		return Network{}, fmt.Errorf("%q is not a network: %w", text, err)
	}
	if !found {
		if strings.HasPrefix(plain, "any") {
			return Network{Address: address, Bare: true}, nil
		}
		return Network{Address: address, Bits: address.BitLen(), Bare: true}, nil
	}
	bits, err := strconv.ParseUint(length, 10, 8)
	if err != nil || int(bits) > address.BitLen() {
		return Network{}, fmt.Errorf("%q is not a network", text)
	}
	return Network{Address: address, Bits: int(bits)}, nil
}

// Prefix returns the network without the route domain.
func (network Network) Prefix() netip.Prefix {
	return netip.PrefixFrom(network.Address.Addr, network.Bits)
}

// Contains compares the bits of an address, and does not compare the route
// domain.
func (network Network) Contains(address netip.Addr) bool {
	return network.Prefix().Contains(address)
}

// String returns the text of BIG-IP.
func (network Network) String() string {
	text := network.Address.String()
	switch {
	case network.Bare && network.Bits == network.Address.BitLen():
		return text
	case network.Bare && network.Bits == 0 && network.Address.IsUnspecified():
		plain, domain, scoped := strings.Cut(text, "%")
		text = "any"
		if plain == "::" {
			text = "any6"
		}
		if scoped {
			text += "%" + domain
		}
		return text
	}
	return text + "/" + strconv.Itoa(network.Bits)
}

// endpointMessage is the JSON form of both types in the bridge protocol. A
// message with no port is an address.
type endpointMessage struct {
	IP          netip.Addr   `json:"ip"`
	RouteDomain *RouteDomain `json:"route_domain,omitempty"`
	Port        *uint16      `json:"port,omitempty"`
}

func newEndpointMessage(address Address, port *uint16) endpointMessage {
	message := endpointMessage{IP: address.Addr, Port: port}
	if domain, ok := address.RouteDomain(); ok {
		message.RouteDomain = &domain
	}
	return message
}

func (message endpointMessage) address() Address {
	address := NewAddress(message.IP)
	if message.RouteDomain != nil {
		address = address.In(*message.RouteDomain)
	}
	return address
}

func readAddress(stored json.RawMessage) (Address, error) {
	var message endpointMessage
	if err := json.Unmarshal(stored, &message); err != nil || message.Port != nil || !message.IP.IsValid() {
		return Address{}, fmt.Errorf("%s is not an address", stored)
	}
	return message.address(), nil
}

func readDestination(stored json.RawMessage) (Destination, error) {
	var message endpointMessage
	if err := json.Unmarshal(stored, &message); err != nil || message.Port == nil || !message.IP.IsValid() {
		return Destination{}, fmt.Errorf("%s is not a destination", stored)
	}
	address := message.address()
	return Destination{AddrPort: netip.AddrPortFrom(address.Addr, *message.Port), scope: address.scope}, nil
}
