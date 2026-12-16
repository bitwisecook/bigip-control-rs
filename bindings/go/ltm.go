// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"encoding/json"
	"errors"
	"net/netip"
)

const (
	kindLtmNode       = "ltm node"
	kindLtmPool       = "ltm pool"
	kindLtmPoolMember = "ltm pool members"
	kindLtmRule       = "ltm rule"
	kindLtmVirtual    = "ltm virtual"
)

// kinds gives the constructor of each kind that has its own type.
var kinds = map[string]func(object) Object{
	kindLtmNode:       func(o object) Object { return LtmNode{o} },
	kindLtmPool:       func(o object) Object { return LtmPool{o} },
	kindLtmPoolMember: func(o object) Object { return LtmPoolMember{o} },
	kindLtmRule:       func(o object) Object { return LtmRule{o} },
	kindLtmVirtual:    func(o object) Object { return LtmVirtual{o} },
}

// LtmVirtual is a virtual server.
type LtmVirtual struct{ object }

// LtmVirtual finds a virtual server by its full name.
func (view *View) LtmVirtual(name string) (LtmVirtual, error) {
	return find[LtmVirtual](view, ObjectRef{Kind: kindLtmVirtual, Name: name})
}

// LtmVirtuals lists every virtual server, by name.
func (view *View) LtmVirtuals() []LtmVirtual { return list[LtmVirtual](view, kindLtmVirtual) }

// Destination is the address and port on which the virtual server listens.
func (vs LtmVirtual) Destination() Destination {
	destination, _ := readDestination(vs.record().Values["destination"]) // Err reports it.
	return destination
}

// Description is a note for people.
func (vs LtmVirtual) Description() string { return value[string](vs.object, "description") }

// Enabled reports if the virtual server accepts traffic.
func (vs LtmVirtual) Enabled() bool { return value[bool](vs.object, "enabled") }

// IPProtocol is the protocol that the virtual server accepts, such as "tcp" or
// "any".
func (vs LtmVirtual) IPProtocol() string { return value[string](vs.object, "ip-protocol") }

// DefaultPool is the pool that gets the traffic unless something selects
// another one.
func (vs LtmVirtual) DefaultPool() (LtmPool, error) {
	return linked[LtmPool](vs.object, "default-pool")
}

// Rules are the attached iRules, in order.
func (vs LtmVirtual) Rules() ([]LtmRule, error) { return allLinked[LtmRule](vs.object, "rules") }

// Err reports each field with a value that its type cannot hold. The methods
// above return zero for such a field.
func (vs LtmVirtual) Err() error {
	var destination error
	if stored, ok := vs.record().Values["destination"]; ok {
		_, destination = readDestination(stored)
	}
	return errors.Join(destination, check[string](vs.object, "description"),
		check[bool](vs.object, "enabled"), check[string](vs.object, "ip-protocol"))
}

// LtmPool is a group of servers that share traffic.
type LtmPool struct{ object }

// LtmPool finds a pool by its full name.
func (view *View) LtmPool(name string) (LtmPool, error) {
	return find[LtmPool](view, ObjectRef{Kind: kindLtmPool, Name: name})
}

// LtmPools lists every pool, by name.
func (view *View) LtmPools() []LtmPool { return list[LtmPool](view, kindLtmPool) }

// Description is a note for people.
func (pool LtmPool) Description() string { return value[string](pool.object, "description") }

// LoadBalancingMode is how the pool selects a member.
func (pool LtmPool) LoadBalancingMode() string {
	return value[string](pool.object, "load-balancing-mode")
}

// Members lists the members, by name.
func (pool LtmPool) Members() []LtmPoolMember {
	var found []LtmPoolMember
	if view, ok := pool.holder.(*View); ok {
		for _, at := range view.parts[pool.at] {
			if member, ok := view.open(at).(LtmPoolMember); ok {
				found = append(found, member)
			}
		}
	}
	return found
}

// Member finds a member by its full name, such as "/Common/web1:8443".
func (pool LtmPool) Member(name string) (LtmPoolMember, error) {
	view, ok := pool.holder.(*View)
	if !ok {
		reason := &LinkError{Object: pool.Ref(), Field: "members", Target: name, Reason: ErrNotFound}
		return LtmPoolMember{}, reason
	}
	ref := ObjectRef{Kind: kindLtmPoolMember, Name: name, Parent: pool.Ref().key()}
	return find[LtmPoolMember](view, ref)
}

// Monitors are the monitors of the pool. If one link has no object, it returns
// an error.
func (pool LtmPool) Monitors() ([]Object, error) { return allLinked[Object](pool.object, "monitor") }

// MonitorLinks are the links to the monitors as they are configured. Unlike
// Monitors, it never fails.
func (pool LtmPool) MonitorLinks() []LinkState { return pool.states("monitor") }

// Err reports each field with a value that its type cannot hold.
func (pool LtmPool) Err() error {
	return errors.Join(check[string](pool.object, "description"),
		check[string](pool.object, "load-balancing-mode"))
}

// LtmPoolMember is a node and port in a pool.
type LtmPoolMember struct{ object }

// Destination is where the member receives traffic. The address comes from the
// member and the port comes from its name.
func (member LtmPoolMember) Destination() Destination {
	destination, _ := readDestination(member.record().Destination) // Err reports it.
	return destination
}

// Node is the node that gives the member its name.
func (member LtmPoolMember) Node() (LtmNode, error) { return linked[LtmNode](member.object, "node") }

// Description is a note for people.
func (member LtmPoolMember) Description() string { return value[string](member.object, "description") }

// Ratio is the share of traffic of the member, relative to the other members.
func (member LtmPoolMember) Ratio() int64 { return value[int64](member.object, "ratio") }

// PriorityGroup is the group of the member. Higher groups get traffic first.
func (member LtmPoolMember) PriorityGroup() int64 {
	return value[int64](member.object, "priority-group")
}

// Err reports each field with a value that its type cannot hold. A member with
// a hostname has no Destination.
func (member LtmPoolMember) Err() error {
	_, destination := readDestination(member.record().Destination)
	return errors.Join(destination, check[string](member.object, "description"),
		check[int64](member.object, "ratio"), check[int64](member.object, "priority-group"))
}

// LtmNode is a server that gives its name to pool members.
type LtmNode struct{ object }

// LtmNode finds a node by its full name.
func (view *View) LtmNode(name string) (LtmNode, error) {
	return find[LtmNode](view, ObjectRef{Kind: kindLtmNode, Name: name})
}

// LtmNodes lists every node, by name.
func (view *View) LtmNodes() []LtmNode { return list[LtmNode](view, kindLtmNode) }

// Address is the address of the node. BIG-IP accepts it only when it creates
// the node.
func (node LtmNode) Address() Address {
	address, _ := readAddress(node.record().Values["address"]) // Err reports it.
	return address
}

// Description is a note for people.
func (node LtmNode) Description() string { return value[string](node.object, "description") }

// Err reports each field with a value that its type cannot hold. A node with a
// hostname has no Address.
func (node LtmNode) Err() error {
	_, address := readAddress(node.record().Values["address"])
	return errors.Join(address, check[string](node.object, "description"))
}

// LtmRule is an iRule. If its code contains the name of an object, the UsedBy
// method of that object reports the iRule.
type LtmRule struct{ object }

// LtmRule finds an iRule by its full name.
func (view *View) LtmRule(name string) (LtmRule, error) {
	return find[LtmRule](view, ObjectRef{Kind: kindLtmRule, Name: name})
}

// LtmRules lists every iRule, by name.
func (view *View) LtmRules() []LtmRule { return list[LtmRule](view, kindLtmRule) }

// LtmVirtualEdit changes one virtual server in a draft. Each method returns the
// edit, so calls can be joined. Draft.Check reports the first mistake.
type LtmVirtualEdit struct{ edit }

// Edit opens the virtual server in a draft.
func (vs LtmVirtual) Edit(draft *Draft) LtmVirtualEdit { return LtmVirtualEdit{edit{draft, vs.object}} }

// SetDestination sets the address and port on which the virtual server listens.
func (e LtmVirtualEdit) SetDestination(destination Destination) LtmVirtualEdit {
	port := destination.Port()
	e.set("destination", newEndpointMessage(destination.Address(), &port))
	return e
}

// SetDescription sets the note for people.
func (e LtmVirtualEdit) SetDescription(text string) LtmVirtualEdit {
	e.set("description", text)
	return e
}

// ClearDescription removes the note for people.
func (e LtmVirtualEdit) ClearDescription() LtmVirtualEdit {
	e.clear("description")
	return e
}

// SetEnabled tells the virtual server to accept or refuse traffic.
func (e LtmVirtualEdit) SetEnabled(enabled bool) LtmVirtualEdit {
	e.set("enabled", enabled)
	return e
}

// SetDefaultPool sets the pool that gets the traffic unless something selects
// another one.
func (e LtmVirtualEdit) SetDefaultPool(pool LtmPool) LtmVirtualEdit {
	e.link("default-pool", pool)
	return e
}

// ClearDefaultPool removes the default pool.
func (e LtmVirtualEdit) ClearDefaultPool() LtmVirtualEdit {
	e.clear("default-pool")
	return e
}

// SetRules attaches iRules, in order. With no arguments, it removes all of
// them.
func (e LtmVirtualEdit) SetRules(rules ...LtmRule) LtmVirtualEdit {
	if len(rules) == 0 {
		e.clear("rules")
		return e
	}
	targets := make([]Object, len(rules))
	for i, rule := range rules {
		targets[i] = rule
	}
	e.link("rules", targets...)
	return e
}

// LtmPoolEdit changes one pool in a draft.
type LtmPoolEdit struct{ edit }

// Edit opens the pool in a draft.
func (pool LtmPool) Edit(draft *Draft) LtmPoolEdit { return LtmPoolEdit{edit{draft, pool.object}} }

// AddLtmPool adds an empty pool.
func (draft *Draft) AddLtmPool(name string) LtmPoolEdit {
	added := draft.add(&record{Kind: kindLtmPool, Name: name},
		map[string]any{"edit": "add", "kind": kindLtmPool, "name": name})
	return LtmPoolEdit{edit{draft, added}}
}

// Pool is the pool itself, for links in the same draft. A pool that the draft
// added has only a name. Use Draft.Preview to see its other fields.
func (e LtmPoolEdit) Pool() LtmPool { return LtmPool{e.of} }

// SetDescription sets the note for people.
func (e LtmPoolEdit) SetDescription(text string) LtmPoolEdit {
	e.set("description", text)
	return e
}

// ClearDescription removes the note for people.
func (e LtmPoolEdit) ClearDescription() LtmPoolEdit {
	e.clear("description")
	return e
}

// SetLoadBalancingMode sets how the pool selects a member.
func (e LtmPoolEdit) SetLoadBalancingMode(mode string) LtmPoolEdit {
	e.set("load-balancing-mode", mode)
	return e
}

// AddMember adds a node and port, and opens the new member. Use one call for
// each member. To remove a member, use Draft.Delete.
func (e LtmPoolEdit) AddMember(node LtmNode, port uint16) LtmPoolMemberEdit {
	owner, okOwner := e.draft.own(e.Pool())
	source, okSource := e.draft.own(node)
	added := object{}
	if okOwner && okSource {
		added = e.draft.add(&record{Kind: kindLtmPoolMember, Parent: &owner}, map[string]any{
			"edit": "add_part", "owner": owner, "kind": kindLtmPoolMember,
			"named_after": source, "port": port,
		})
	}
	return LtmPoolMemberEdit{edit{e.draft, added}}
}

// LtmPoolMemberEdit changes one pool member in a draft.
type LtmPoolMemberEdit struct{ edit }

// Edit opens the member in a draft.
func (member LtmPoolMember) Edit(draft *Draft) LtmPoolMemberEdit {
	return LtmPoolMemberEdit{edit{draft, member.object}}
}

// SetDescription sets the note for people.
func (e LtmPoolMemberEdit) SetDescription(text string) LtmPoolMemberEdit {
	e.set("description", text)
	return e
}

// ClearDescription removes the note for people.
func (e LtmPoolMemberEdit) ClearDescription() LtmPoolMemberEdit {
	e.clear("description")
	return e
}

// SetRatio sets the share of traffic of the member, relative to the other
// members.
func (e LtmPoolMemberEdit) SetRatio(ratio int64) LtmPoolMemberEdit {
	e.set("ratio", ratio)
	return e
}

// SetPriorityGroup sets the group of the member. Higher groups get traffic
// first.
func (e LtmPoolMemberEdit) SetPriorityGroup(group int64) LtmPoolMemberEdit {
	e.set("priority-group", group)
	return e
}

// LtmNodeEdit changes one node in a draft.
type LtmNodeEdit struct{ edit }

// Edit opens the node in a draft.
func (node LtmNode) Edit(draft *Draft) LtmNodeEdit { return LtmNodeEdit{edit{draft, node.object}} }

// AddLtmNode adds a node. You cannot change its address after this call.
func (draft *Draft) AddLtmNode(name string, address Address) LtmNodeEdit {
	message := newEndpointMessage(address, nil)
	stored, err := json.Marshal(message)
	if err == nil && address.Addr == (netip.Addr{}) {
		err = errors.New("a node needs an address")
	}
	if err != nil && draft.err == nil {
		draft.err = err
	}
	added := draft.add(
		&record{Kind: kindLtmNode, Name: name, Values: map[string]json.RawMessage{"address": stored}},
		map[string]any{"edit": "add", "kind": kindLtmNode, "name": name},
	)
	e := LtmNodeEdit{edit{draft, added}}
	e.set("address", message)
	return e
}

// Node is the node itself, for pool members in the same draft.
func (e LtmNodeEdit) Node() LtmNode { return LtmNode{e.of} }

// SetDescription sets the note for people.
func (e LtmNodeEdit) SetDescription(text string) LtmNodeEdit {
	e.set("description", text)
	return e
}

// ClearDescription removes the note for people.
func (e LtmNodeEdit) ClearDescription() LtmNodeEdit {
	e.clear("description")
	return e
}
