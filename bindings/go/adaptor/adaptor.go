// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package adaptor binds a driver to the model. An [Adaptor] reads one device or
// archive: it follows virtual servers, pools, monitors and DNS objects, loads
// linked objects into a model.View, writes a secret, and reads or changes the
// device through the tmsh, REST and Declarative API drivers.
package adaptor

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"strings"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/seal"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// Adaptor connects an authority to the driver that reads it. It holds no open
// connection. Only a method that takes a context reads the source.
type Adaptor struct {
	client bigip.Client
	// fmt cannot call ReadDriver.String through a field that is not exported,
	// and would show the password. It shows only the address of a function.
	driver    *seal.Sealed[transport.ReadDriver]
	authority string
	// These are pointers, because a resolver and a transport are not always
	// comparable, and fmt can show their fields.
	secrets   *secret.SecretResolver
	transport *http.RoundTripper
}

// New returns an adaptor for an authority. It does not open a connection.
func New(client bigip.Client, authority string, driver transport.ReadDriver) Adaptor {
	adaptor := Adaptor{client: client, authority: authority}
	if secrets := driver.Secrets; secrets != nil {
		adaptor.secrets = &secrets
	}
	if transport := driver.Transport; transport != nil {
		adaptor.transport = &transport
	}
	driver.Secrets, driver.Transport = nil, nil
	adaptor.driver = seal.New(driver)
	return adaptor
}

// settings returns a copy of the driver settings, without the resolver and the
// transport.
func (adaptor Adaptor) settings() transport.ReadDriver { return adaptor.driver.Get() }

// connected returns the driver with its transport.
func (adaptor Adaptor) connected() transport.ReadDriver {
	driver := adaptor.settings()
	if adaptor.transport != nil {
		driver.Transport = *adaptor.transport
	}
	return driver
}

// full returns the driver with its transport and its resolver.
func (adaptor Adaptor) full() transport.ReadDriver {
	driver := adaptor.connected()
	if adaptor.secrets != nil {
		driver.Secrets = *adaptor.secrets
	}
	return driver
}

// invoke runs an operation on the device of the adaptor.
func (adaptor Adaptor) invoke(ctx context.Context, operation string, input, result any) error {
	return transport.Invoke(ctx, adaptor.client, adaptor.connected(), operation, input, result)
}

// ObserveInput selects an object and the fields to read. If Writer is set, the
// driver must be connected to that device.
type ObserveInput struct {
	Driver transport.ReadDriver `json:"driver"`
	ID     model.ObjectID       `json:"id"`
	Fields []string             `json:"fields"`
	Writer string               `json:"writer,omitempty"`
}

// ObserveResult is an observation and the identity of the device. Writer is nil
// for an archive.
type ObserveResult struct {
	Writer      *string           `json:"writer"`
	Observation model.Observation `json:"observation"`
}

// Observe reads some fields of one object. Examine the state of the observation
// before you use its value.
func Observe(ctx context.Context, client bigip.Client, input ObserveInput) (ObserveResult, error) {
	var result ObserveResult
	driver := input.Driver
	input.Driver.Transport = nil
	err := transport.Invoke(ctx, client, driver, "managed_observe", input, &result)
	return result, err
}

// ProjectionError reports a property that the driver did not establish. State
// is the state of the observation.
type ProjectionError struct {
	ID       model.ObjectID
	Property string
	State    model.ObservationState
}

func (err *ProjectionError) Error() string {
	return fmt.Sprintf("%s: cannot establish %s (%s)", err.ID.Name, err.Property, err.State)
}

// ManagedObject is an object identity together with the adaptor that reads it.
type ManagedObject struct {
	adaptor Adaptor
	id      model.ObjectID
}

// ID returns the estate identity.
func (object ManagedObject) ID() model.ObjectID { return object.id }

// Path returns the full path, or an empty path for a name that has no folder.
func (object ManagedObject) Path() model.ObjectPath { return object.id.Path() }

// Observe reads the named properties. Examine the state of the observation
// before you use its value.
func (object ManagedObject) Observe(ctx context.Context, fields ...string) (ObserveResult, error) {
	return Observe(ctx, object.adaptor.client, ObserveInput{Driver: object.adaptor.connected(), ID: object.id, Fields: fields})
}

// Reference returns an object from its kind and full path.
func (adaptor Adaptor) Reference(kind model.ObjectKind, text string) (ManagedObject, error) {
	id, err := model.NewObjectID(adaptor.authority, kind, text)
	return ManagedObject{adaptor: adaptor, id: id}, err
}

// Resolve returns an object from its estate identity. It rejects an identity
// from another authority, or one whose partition does not agree with its path.
func (adaptor Adaptor) Resolve(id model.ObjectID) (ManagedObject, error) {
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
	if result.Observation.State == model.Present {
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

// VirtualServer is a virtual server. Its methods follow links to other objects.
type VirtualServer struct{ ManagedObject }

// VirtualServer returns a virtual server from its full path.
func (adaptor Adaptor) VirtualServer(path string) (VirtualServer, error) {
	object, err := adaptor.Reference(model.VirtualKind, path)
	return VirtualServer{object}, err
}

// VirtualReadback is the configuration of a virtual server from one read.
type VirtualReadback struct {
	// Revision identifies the observation.
	Revision string
	// Destination is the endpoint on which the virtual server listens.
	Destination model.Endpoint
	// Pool is the default pool, or nil if the virtual server has none.
	Pool *Pool
	// Rules are the attached iRules, in configured order.
	Rules []Rule
}

// ReadConfiguration reads the listener, the default pool and the iRules with
// one revision. It returns a ProjectionError if the driver cannot establish all
// three.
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
	if observation.State == model.Present {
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
	destination, err := model.ParseEndpoint(ctx, virtual.adaptor.client, *fields.Destination)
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

// Destination reads the endpoint on which the virtual server listens.
func (virtual VirtualServer) Destination(ctx context.Context) (model.Endpoint, error) {
	source, err := property[string](ctx, virtual.ManagedObject, "destination")
	if err != nil {
		return model.Endpoint{}, err
	}
	return model.ParseEndpoint(ctx, virtual.adaptor.client, source)
}

// Pool returns the default pool, or nil if the driver confirms that there is
// none.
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

// ObjectLink is a link between two objects and the property that holds it.
type ObjectLink[T any] struct {
	Parent   ManagedObject
	Property string
	Target   T
}

// PoolLink returns the link to the default pool, or nil if there is none.
func (virtual VirtualServer) PoolLink(ctx context.Context) (*ObjectLink[Pool], error) {
	pool, err := virtual.Pool(ctx)
	if err != nil || pool == nil {
		return nil, err
	}
	return &ObjectLink[Pool]{Parent: virtual.ManagedObject, Property: "pool", Target: *pool}, nil
}

// Rules returns the attached iRules, in configured order.
func (virtual VirtualServer) Rules(ctx context.Context) ([]Rule, error) {
	paths, err := property[[]string](ctx, virtual.ManagedObject, "rule_paths")
	if err != nil {
		return nil, err
	}
	return links(virtual.ManagedObject, paths, virtual.adaptor.Rule)
}

// Pool is an LTM pool.
type Pool struct{ ManagedObject }

// Pool returns an LTM pool from its full path.
func (adaptor Adaptor) Pool(path string) (Pool, error) {
	object, err := adaptor.Reference(model.PoolKind, path)
	return Pool{object}, err
}

// PoolMember is a configured member. Endpoint is nil if the driver cannot
// resolve the address of the member.
type PoolMember struct {
	Name     string
	Endpoint *model.Endpoint
	Pool     Pool
}

type poolMemberProjection struct {
	Name     string  `json:"name"`
	Endpoint *string `json:"endpoint"`
}

// PoolReadback is the configuration of a pool from one read.
type PoolReadback struct {
	// Revision identifies the observation.
	Revision string
	// Members are the configured members, in the order that the driver returns.
	Members []PoolMember
	// MonitorPolicy is the configured monitor policy.
	MonitorPolicy model.MonitorPolicy
}

// ReadConfiguration reads the members and the monitor policy together. The
// members come in pages, thus the REST driver reads the policy and the pool
// generation before the first page and after the last page. If the pool
// changed, or the driver cannot establish a field, the method returns a
// ProjectionError.
func (pool Pool) ReadConfiguration(ctx context.Context) (PoolReadback, error) {
	result, err := pool.Observe(ctx, "member_endpoints", "monitor_policy")
	if err != nil {
		return PoolReadback{}, err
	}
	observation := result.Observation
	var fields struct {
		Members       *[]poolMemberProjection `json:"member_endpoints"`
		MonitorPolicy *model.MonitorPolicy    `json:"monitor_policy"`
	}
	if observation.State == model.Present {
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

// Members returns all the configured members, with or without an endpoint.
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
	endpoints, err := model.ParseEndpoints(ctx, pool.adaptor.client, sources)
	if err != nil {
		return nil, err
	}
	for i, index := range indexes {
		members[index].Endpoint = &endpoints[i]
	}
	return members, nil
}

// ConfiguredEndpoints returns the endpoint that each member name contains. If
// one name does not contain an endpoint, it returns a ProjectionError. Use
// Destinations for the resolved endpoints.
func (pool Pool) ConfiguredEndpoints(ctx context.Context) ([]model.Endpoint, error) {
	sources, err := property[[]string](ctx, pool.ManagedObject, "members")
	if err != nil {
		return nil, err
	}
	return model.ParseEndpoints(ctx, pool.adaptor.client, sources)
}

// Destinations returns the endpoints of the members that have one.
func (pool Pool) Destinations(ctx context.Context) ([]model.Endpoint, error) {
	members, err := pool.Members(ctx)
	if err != nil {
		return nil, err
	}
	var endpoints []model.Endpoint
	for _, member := range members {
		if member.Endpoint != nil {
			endpoints = append(endpoints, *member.Endpoint)
		}
	}
	return endpoints, nil
}

// MonitorPolicy reads the monitor policy of the pool.
func (pool Pool) MonitorPolicy(ctx context.Context) (model.MonitorPolicy, error) {
	return property[model.MonitorPolicy](ctx, pool.ManagedObject, "monitor_policy")
}

// Monitors returns the monitors that the monitor policy names.
func (pool Pool) Monitors(ctx context.Context) ([]Monitor, error) {
	policy, err := pool.MonitorPolicy(ctx)
	if err != nil {
		return nil, err
	}
	return links(pool.ManagedObject, policy.Monitors, pool.adaptor.Monitor)
}

// Rule is an iRule.
type Rule struct{ ManagedObject }

// Rule returns an iRule from its full path.
func (adaptor Adaptor) Rule(path string) (Rule, error) {
	object, err := adaptor.Reference(model.RuleKind, path)
	return Rule{object}, err
}

// Source reads the source code of the iRule.
func (rule Rule) Source(ctx context.Context) (string, error) {
	return property[string](ctx, rule.ManagedObject, "source")
}

// Monitor is an LTM monitor. The REST and tmsh drivers read TCP monitors only.
type Monitor struct{ ManagedObject }

// Monitor returns a monitor from its full path.
func (adaptor Adaptor) Monitor(path string) (Monitor, error) {
	object, err := adaptor.Reference(model.MonitorKind, path)
	return Monitor{object}, err
}

// Type reads the type of the monitor from an archive or through tmsh. The REST
// driver does not give it.
func (monitor Monitor) Type(ctx context.Context) (string, error) {
	return property[string](ctx, monitor.ManagedObject, "type")
}

// MonitorTiming is the configured timing of a monitor from one read.
type MonitorTiming struct {
	// Revision identifies the observation.
	Revision string
	// Interval is the time between probes, in seconds.
	Interval uint64
	// Timeout is the time without a good reply before the monitor fails, in
	// seconds.
	Timeout uint64
}

// ReadTiming reads the interval and the timeout with one revision.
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
	if observation.State == model.Present {
		if err := json.Unmarshal(observation.Value, &fields); err != nil {
			return MonitorTiming{}, fmt.Errorf("decode monitor timing on %s: %w", monitor.Path(), err)
		}
	}
	if observation.Revision == "" || fields.Interval == nil || fields.Timeout == nil {
		return MonitorTiming{}, &ProjectionError{monitor.ID(), "timing", observation.State}
	}
	return MonitorTiming{Revision: observation.Revision, Interval: *fields.Interval, Timeout: *fields.Timeout}, nil
}

// Interval reads the time between probes, in seconds.
func (monitor Monitor) Interval(ctx context.Context) (uint64, error) {
	return property[uint64](ctx, monitor.ManagedObject, "interval")
}

// Timeout reads the time before the monitor fails, in seconds.
func (monitor Monitor) Timeout(ctx context.Context) (uint64, error) {
	return property[uint64](ctx, monitor.ManagedObject, "timeout")
}

// DNSPool is a BIG-IP DNS pool.
type DNSPool struct{ ManagedObject }

// DNSPool returns a BIG-IP DNS pool from its full path.
func (adaptor Adaptor) DNSPool(path string) (DNSPool, error) {
	object, err := adaptor.Reference(model.DNSPoolKind, path)
	return DNSPool{object}, err
}

// RecordType reads the DNS record type of the pool.
func (pool DNSPool) RecordType(ctx context.Context) (string, error) {
	return property[string](ctx, pool.ManagedObject, "record_type")
}

// MemberNames reads the names of the members. Each name includes its server.
func (pool DNSPool) MemberNames(ctx context.Context) ([]string, error) {
	return property[[]string](ctx, pool.ManagedObject, "members")
}

// WideIP is a BIG-IP DNS wide IP.
type WideIP struct{ ManagedObject }

// WideIP returns a wide IP from its full path.
func (adaptor Adaptor) WideIP(path string) (WideIP, error) {
	object, err := adaptor.Reference(model.WideIPKind, path)
	return WideIP{object}, err
}

// RecordType reads the DNS record type of the wide IP.
func (wideIP WideIP) RecordType(ctx context.Context) (string, error) {
	return property[string](ctx, wideIP.ManagedObject, "record_type")
}

// Pools returns the DNS pools of the wide IP.
func (wideIP WideIP) Pools(ctx context.Context) ([]DNSPool, error) {
	paths, err := property[[]string](ctx, wideIP.ManagedObject, "pools")
	if err != nil {
		return nil, err
	}
	return links(wideIP.ManagedObject, paths, wideIP.adaptor.DNSPool)
}
