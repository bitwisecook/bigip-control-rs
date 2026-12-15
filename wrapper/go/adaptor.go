// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"fmt"
	"strings"
)

// ArchiveFormat identifies a read-only configuration source.
type ArchiveFormat string

const (
	SCF    ArchiveFormat = "scf"
	UCS    ArchiveFormat = "ucs"
	QKView ArchiveFormat = "qkview"
)

// Archive opens a snapshot through the shared read adaptor.
func Archive(path string, format ArchiveFormat) ReadDriver {
	return ReadDriver{Kind: ArchiveDriver, Path: path, Format: string(format)}
}

// Adaptor binds one configuration authority to one read driver.
// Network operations accept a context at the point of use.
type Adaptor struct {
	client    Client
	driver    ReadDriver
	authority string
}

// Adaptor binds typed objects to a driver without opening a connection.
func (client Client) Adaptor(authority string, driver ReadDriver) Adaptor {
	return Adaptor{client: client, authority: authority, driver: driver}
}

// ProjectionError reports the state of a property a driver could not establish.
type ProjectionError struct {
	ID       ObjectID
	Property string
	State    ObservationState
}

func (err *ProjectionError) Error() string {
	return fmt.Sprintf("%s: cannot establish %s (%s)", err.ID.Name, err.Property, err.State)
}

// ManagedObject is an identity bound to a read adaptor.
type ManagedObject struct {
	adaptor Adaptor
	id      ObjectID
}

// ID returns the portable estate identity.
func (object ManagedObject) ID() ObjectID { return object.id }

// Path returns the fully qualified path.
func (object ManagedObject) Path() ObjectPath { return object.id.Path() }

// Observe reads caller-selected properties and retains the observation state.
func (object ManagedObject) Observe(ctx context.Context, fields ...string) (ObserveResult, error) {
	return object.adaptor.client.Observe(ctx, ObserveInput{Driver: object.adaptor.driver, ID: object.id, Fields: fields})
}

// Reference binds a kind and a qualified object path.
func (adaptor Adaptor) Reference(kind ObjectKind, text string) (ManagedObject, error) {
	id, err := NewObjectID(adaptor.authority, kind, text)
	return ManagedObject{adaptor: adaptor, id: id}, err
}

// Resolve binds an estate identity to the matching authority and partition.
func (adaptor Adaptor) Resolve(id ObjectID) (ManagedObject, error) {
	object, err := adaptor.Reference(id.Kind, id.Name)
	if err != nil {
		return ManagedObject{}, err
	}
	if object.ID() != id {
		return ManagedObject{}, fmt.Errorf("identity %s does not belong to authority %q and its path partition", id.Name, adaptor.authority)
	}
	return object, nil
}

func property[T any](ctx context.Context, object ManagedObject, name string) (T, error) {
	var value T
	result, err := object.Observe(ctx, name)
	if err != nil {
		return value, err
	}
	var fields map[string]json.RawMessage
	if result.Observation.State == Present {
		if err := json.Unmarshal(result.Observation.Value, &fields); err != nil {
			return value, err
		}
	}
	raw, found := fields[name]
	if !found {
		return value, &ProjectionError{object.ID(), name, result.Observation.State}
	}
	if err := json.Unmarshal(raw, &value); err != nil {
		return value, fmt.Errorf("decode %s on %s: %w", name, object.Path(), err)
	}
	return value, nil
}

func (object ManagedObject) linkedPath(reference string) string {
	if strings.HasPrefix(reference, "/") {
		return reference
	}
	return string(object.Path().Folder()) + "/" + reference
}

func links[T any](object ManagedObject, paths []string, bind func(string) (T, error)) ([]T, error) {
	result := make([]T, 0, len(paths))
	for _, path := range paths {
		target, err := bind(object.linkedPath(path))
		if err != nil {
			return nil, err
		}
		result = append(result, target)
	}
	return result, nil
}

// VirtualServer is a virtual server with linked configuration objects.
type VirtualServer struct{ ManagedObject }

// VirtualServer binds a virtual server path to the adaptor.
func (adaptor Adaptor) VirtualServer(path string) (VirtualServer, error) {
	object, err := adaptor.Reference(VirtualKind, path)
	return VirtualServer{object}, err
}

// VirtualReadback holds a virtual server's listener and linked configuration.
type VirtualReadback struct {
	// Revision identifies the observation established by the driver.
	Revision string
	// Destination is the configured listener endpoint.
	Destination Endpoint
	// Pool is the default backend, or nil when no pool is configured.
	Pool *Pool
	// Rules are the attached iRules in configured order.
	Rules []Rule
}

// ReadConfiguration reads the listener, default pool and iRules with one revision.
func (virtual VirtualServer) ReadConfiguration(ctx context.Context) (VirtualReadback, error) {
	result, err := virtual.Observe(ctx, "destination", "pool", "rule_paths")
	if err != nil {
		return VirtualReadback{}, err
	}
	observation := result.Observation
	var fields struct {
		Destination *string         `json:"destination"`
		Pool        json.RawMessage `json:"pool"`
		Rules       *[]string       `json:"rule_paths"`
	}
	if observation.State == Present {
		if err := json.Unmarshal(observation.Value, &fields); err != nil {
			return VirtualReadback{}, fmt.Errorf("decode virtual configuration on %s: %w", virtual.Path(), err)
		}
	}
	if observation.Revision == "" || fields.Destination == nil || fields.Pool == nil || fields.Rules == nil {
		return VirtualReadback{}, &ProjectionError{virtual.ID(), "configuration", observation.State}
	}
	var poolPath *string
	if err := json.Unmarshal(fields.Pool, &poolPath); err != nil {
		return VirtualReadback{}, fmt.Errorf("decode default pool on %s: %w", virtual.Path(), err)
	}
	destination, err := virtual.adaptor.client.ParseEndpoint(ctx, *fields.Destination)
	if err != nil {
		return VirtualReadback{}, err
	}
	pool, err := virtual.poolReference(poolPath)
	if err != nil {
		return VirtualReadback{}, err
	}
	rules, err := links(virtual.ManagedObject, *fields.Rules, virtual.adaptor.Rule)
	if err != nil {
		return VirtualReadback{}, err
	}
	return VirtualReadback{Revision: observation.Revision, Destination: destination, Pool: pool, Rules: rules}, nil
}

// Destination reads the virtual server's listener endpoint.
func (virtual VirtualServer) Destination(ctx context.Context) (Endpoint, error) {
	source, err := property[string](ctx, virtual.ManagedObject, "destination")
	if err != nil {
		return Endpoint{}, err
	}
	return virtual.adaptor.client.ParseEndpoint(ctx, source)
}

// Pool returns the default pool, or nil when the driver confirms no pool.
func (virtual VirtualServer) Pool(ctx context.Context) (*Pool, error) {
	path, err := property[*string](ctx, virtual.ManagedObject, "pool")
	if err != nil {
		return nil, err
	}
	return virtual.poolReference(path)
}

func (virtual VirtualServer) poolReference(path *string) (*Pool, error) {
	if path == nil {
		return nil, nil
	}
	pool, err := virtual.adaptor.Pool(virtual.linkedPath(*path))
	if err != nil {
		return nil, err
	}
	return &pool, nil
}

// ObjectLink records the source property and its resolved target.
type ObjectLink[T any] struct {
	Parent   ManagedObject
	Property string
	Target   T
}

// PoolLink follows the default pool and preserves the reference's origin.
func (virtual VirtualServer) PoolLink(ctx context.Context) (*ObjectLink[Pool], error) {
	pool, err := virtual.Pool(ctx)
	if err != nil || pool == nil {
		return nil, err
	}
	return &ObjectLink[Pool]{Parent: virtual.ManagedObject, Property: "pool", Target: *pool}, nil
}

// Rules follows the iRule attachments in configured order.
func (virtual VirtualServer) Rules(ctx context.Context) ([]Rule, error) {
	paths, err := property[[]string](ctx, virtual.ManagedObject, "rule_paths")
	if err != nil {
		return nil, err
	}
	return links(virtual.ManagedObject, paths, virtual.adaptor.Rule)
}

// Pool is an LTM pool bound to its read driver.
type Pool struct{ ManagedObject }

// Pool binds an LTM pool path to the adaptor.
func (adaptor Adaptor) Pool(path string) (Pool, error) {
	object, err := adaptor.Reference(PoolKind, path)
	return Pool{object}, err
}

// PoolMember keeps the configured name separate from its optional endpoint.
type PoolMember struct {
	Name     string
	Endpoint *Endpoint
	Pool     Pool
}

type poolMemberProjection struct {
	Name     string  `json:"name"`
	Endpoint *string `json:"endpoint"`
}

// PoolReadback holds a pool's configured members, monitor policy and observation revision.
type PoolReadback struct {
	// Revision identifies the observation established by the driver.
	Revision string
	// Members retains configured names and optional resolved endpoints.
	Members []PoolMember
	// MonitorPolicy retains the configured mode, quorum and qualified monitor paths.
	MonitorPolicy MonitorPolicy
}

// ReadConfiguration reads members and monitor policy together. The REST driver
// rechecks the policy and pool generation around the paged members read.
// A ProjectionError reports that the driver could not establish both fields.
func (pool Pool) ReadConfiguration(ctx context.Context) (PoolReadback, error) {
	result, err := pool.Observe(ctx, "member_endpoints", "monitor_policy")
	if err != nil {
		return PoolReadback{}, err
	}
	observation := result.Observation
	var fields struct {
		Members       *[]poolMemberProjection `json:"member_endpoints"`
		MonitorPolicy *MonitorPolicy          `json:"monitor_policy"`
	}
	if observation.State == Present {
		if err := json.Unmarshal(observation.Value, &fields); err != nil {
			return PoolReadback{}, fmt.Errorf("decode pool configuration on %s: %w", pool.Path(), err)
		}
	}
	if observation.Revision == "" || fields.Members == nil || fields.MonitorPolicy == nil {
		return PoolReadback{}, &ProjectionError{pool.ID(), "configuration", observation.State}
	}
	members, err := pool.decodeMembers(ctx, *fields.Members)
	if err != nil {
		return PoolReadback{}, err
	}
	return PoolReadback{Revision: observation.Revision, Members: members, MonitorPolicy: *fields.MonitorPolicy}, nil
}

// Members reads named members even if the snapshot cannot resolve their endpoints.
func (pool Pool) Members(ctx context.Context) ([]PoolMember, error) {
	rows, err := property[[]poolMemberProjection](ctx, pool.ManagedObject, "member_endpoints")
	if err != nil {
		return nil, err
	}
	return pool.decodeMembers(ctx, rows)
}

func (pool Pool) decodeMembers(ctx context.Context, rows []poolMemberProjection) ([]PoolMember, error) {
	members := make([]PoolMember, len(rows))
	var sources []string
	var indexes []int
	for i, row := range rows {
		members[i] = PoolMember{Name: row.Name, Pool: pool}
		if row.Endpoint != nil {
			sources = append(sources, *row.Endpoint)
			indexes = append(indexes, i)
		}
	}
	endpoints, err := pool.adaptor.client.parseEndpoints(ctx, sources)
	if err != nil {
		return nil, err
	}
	for i, index := range indexes {
		members[index].Endpoint = &endpoints[i]
	}
	return members, nil
}

// ConfiguredEndpoints reads endpoint-shaped member names as written in the configuration.
func (pool Pool) ConfiguredEndpoints(ctx context.Context) ([]Endpoint, error) {
	sources, err := property[[]string](ctx, pool.ManagedObject, "members")
	if err != nil {
		return nil, err
	}
	return pool.adaptor.client.parseEndpoints(ctx, sources)
}

// Destinations returns the resolvable endpoints of the pool's members.
func (pool Pool) Destinations(ctx context.Context) ([]Endpoint, error) {
	members, err := pool.Members(ctx)
	if err != nil {
		return nil, err
	}
	var endpoints []Endpoint
	for _, member := range members {
		if member.Endpoint != nil {
			endpoints = append(endpoints, *member.Endpoint)
		}
	}
	return endpoints, nil
}

// MonitorPolicy reads the managed pool monitor expression.
func (pool Pool) MonitorPolicy(ctx context.Context) (MonitorPolicy, error) {
	return property[MonitorPolicy](ctx, pool.ManagedObject, "monitor_policy")
}

// Monitors follows the monitor references in the policy.
func (pool Pool) Monitors(ctx context.Context) ([]Monitor, error) {
	policy, err := pool.MonitorPolicy(ctx)
	if err != nil {
		return nil, err
	}
	return links(pool.ManagedObject, policy.Monitors, pool.adaptor.Monitor)
}

// Rule is a managed iRule.
type Rule struct{ ManagedObject }

// Rule binds an iRule path to the adaptor.
func (adaptor Adaptor) Rule(path string) (Rule, error) {
	object, err := adaptor.Reference(RuleKind, path)
	return Rule{object}, err
}

// Source reads the iRule source text.
func (rule Rule) Source(ctx context.Context) (string, error) {
	return property[string](ctx, rule.ManagedObject, "source")
}

// Monitor is a managed TCP monitor.
type Monitor struct{ ManagedObject }

// Monitor binds a monitor path to the adaptor.
func (adaptor Adaptor) Monitor(path string) (Monitor, error) {
	object, err := adaptor.Reference(MonitorKind, path)
	return Monitor{object}, err
}

// Type reads the monitor type recorded by the driver.
func (monitor Monitor) Type(ctx context.Context) (string, error) {
	return property[string](ctx, monitor.ManagedObject, "type")
}

// MonitorTiming holds configured probe timing and the observation revision.
type MonitorTiming struct {
	// Revision identifies the observation established by the driver.
	Revision string
	// Interval is the probe interval in seconds.
	Interval uint64
	// Timeout is the failure timeout in seconds.
	Timeout uint64
}

// ReadTiming reads the interval and timeout in one observation.
func (monitor Monitor) ReadTiming(ctx context.Context) (MonitorTiming, error) {
	result, err := monitor.Observe(ctx, "interval", "timeout")
	if err != nil {
		return MonitorTiming{}, err
	}
	observation := result.Observation
	var fields struct {
		Interval *uint64 `json:"interval"`
		Timeout  *uint64 `json:"timeout"`
	}
	if observation.State == Present {
		if err := json.Unmarshal(observation.Value, &fields); err != nil {
			return MonitorTiming{}, fmt.Errorf("decode monitor timing on %s: %w", monitor.Path(), err)
		}
	}
	if observation.Revision == "" || fields.Interval == nil || fields.Timeout == nil {
		return MonitorTiming{}, &ProjectionError{monitor.ID(), "timing", observation.State}
	}
	return MonitorTiming{Revision: observation.Revision, Interval: *fields.Interval, Timeout: *fields.Timeout}, nil
}

// Interval reads the probe interval in seconds.
func (monitor Monitor) Interval(ctx context.Context) (uint64, error) {
	return property[uint64](ctx, monitor.ManagedObject, "interval")
}

// Timeout reads the failure timeout in seconds.
func (monitor Monitor) Timeout(ctx context.Context) (uint64, error) {
	return property[uint64](ctx, monitor.ManagedObject, "timeout")
}

// DNSPool is the managed view of a BIG-IP DNS pool.
type DNSPool struct{ ManagedObject }

// DNSPool binds a BIG-IP DNS pool to the adaptor.
func (adaptor Adaptor) DNSPool(path string) (DNSPool, error) {
	object, err := adaptor.Reference(DNSPoolKind, path)
	return DNSPool{object}, err
}

// RecordType reads the pool's configured DNS record type.
func (pool DNSPool) RecordType(ctx context.Context) (string, error) {
	return property[string](ctx, pool.ManagedObject, "record_type")
}

// MemberNames reads the server-qualified names of its DNS members.
func (pool DNSPool) MemberNames(ctx context.Context) ([]string, error) {
	return property[[]string](ctx, pool.ManagedObject, "members")
}

// WideIP is a BIG-IP DNS Wide IP with linked DNS pools.
type WideIP struct{ ManagedObject }

// WideIP binds a Wide IP path to the adaptor.
func (adaptor Adaptor) WideIP(path string) (WideIP, error) {
	object, err := adaptor.Reference(WideIPKind, path)
	return WideIP{object}, err
}

// RecordType reads the Wide IP's configured DNS record type.
func (wideIP WideIP) RecordType(ctx context.Context) (string, error) {
	return property[string](ctx, wideIP.ManagedObject, "record_type")
}

// Pools follows the Wide IP's DNS pool references.
func (wideIP WideIP) Pools(ctx context.Context) ([]DNSPool, error) {
	paths, err := property[[]string](ctx, wideIP.ManagedObject, "pools")
	if err != nil {
		return nil, err
	}
	return links(wideIP.ManagedObject, paths, wideIP.adaptor.DNSPool)
}
