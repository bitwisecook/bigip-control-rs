// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
)

// ObjectKind is the managed kind of an estate object.
type ObjectKind string

const (
	MonitorKind          ObjectKind = "monitor"
	PoolKind             ObjectKind = "pool"
	RuleKind             ObjectKind = "rule"
	VirtualKind          ObjectKind = "virtual"
	ProfileKind          ObjectKind = "profile"
	FirewallPolicyKind   ObjectKind = "firewall_policy"
	WAFPolicyKind        ObjectKind = "waf_policy"
	DNSServerVirtualKind ObjectKind = "dns_server_virtual"
	DNSPoolKind          ObjectKind = "dns_pool"
	WideIPKind           ObjectKind = "wide_ip"
)

// ObjectID names an object in a partition on a configuration authority.
type ObjectID struct {
	Authority string     `json:"authority"`
	Partition string     `json:"partition"`
	Kind      ObjectKind `json:"kind"`
	Name      string     `json:"name"`
}

// AuthorityKind is the configuration plane that owns an object.
type AuthorityKind string

const (
	LTMAuthority      AuthorityKind = "ltm"
	DNSAuthority      AuthorityKind = "dns"
	WAFAuthority      AuthorityKind = "waf"
	FirewallAuthority AuthorityKind = "firewall"
)

// Authority identifies a configuration writer and its members.
type Authority struct {
	Kind    AuthorityKind `json:"kind"`
	Writer  string        `json:"writer"`
	Members []string      `json:"members"`
}

// EstateObject describes the desired object and its prerequisites. Desired
// contains the kind-specific JSON properties.
type EstateObject struct {
	ID       ObjectID        `json:"id"`
	Desired  json.RawMessage `json:"desired"`
	Requires []ObjectID      `json:"requires,omitempty"`
	Borrowed bool            `json:"borrowed,omitempty"`
}

// Site associates a listener with its DNS member.
type Site struct {
	Name      string   `json:"name"`
	Listener  ObjectID `json:"listener"`
	DNSMember ObjectID `json:"dns_member"`
}

// Manifest is an application topology and its desired estate objects.
type Manifest struct {
	Application string               `json:"application"`
	Revision    string               `json:"revision"`
	Authorities map[string]Authority `json:"authorities"`
	Sites       []Site               `json:"sites"`
	Publication ObjectID             `json:"publication"`
	Objects     []EstateObject       `json:"objects"`
}

// ObservationState distinguishes absence, a versioned absence, presence and
// an unknown observation.
type ObservationState string

const (
	Absent          ObservationState = "absent"
	VersionedAbsent ObservationState = "versioned_absent"
	Present         ObservationState = "present"
	Unknown         ObservationState = "unknown"
)

// Observation carries the revision and kind-specific value supplied by the
// caller. Present observations require Value, and Restorable defaults to false.
type Observation struct {
	State      ObservationState `json:"state"`
	Revision   string           `json:"revision,omitempty"`
	Owner      *string          `json:"owner,omitempty"`
	Value      json.RawMessage  `json:"value,omitempty"`
	Restorable bool             `json:"restorable"`
}

// ObservedObject associates a supplied observation with an object.
type ObservedObject struct {
	ID          ObjectID    `json:"id"`
	Observation Observation `json:"observation"`
}

// EstateInput supplies a manifest and any observations to compare against it.
type EstateInput struct {
	Manifest Manifest         `json:"manifest"`
	Observed []ObservedObject `json:"observed,omitempty"`
}

// PlanStep is one object and its prerequisites in dependency order.
type PlanStep struct {
	ID         ObjectID   `json:"id"`
	Requires   []ObjectID `json:"requires"`
	Activation bool       `json:"activation"`
}

// PreviewAction describes how a plan step differs from the observed state.
type PreviewAction string

const (
	Create           PreviewAction = "create"
	Update           PreviewAction = "update"
	AlreadySatisfied PreviewAction = "already_satisfied"
	Blocked          PreviewAction = "blocked"
)

// PreviewStep adds the proposed action and optional explanation.
type PreviewStep struct {
	PlanStep
	Action PreviewAction `json:"action"`
	Reason *string       `json:"reason"`
}

// PreviewEstate compares the supplied observations to a validated manifest.
func (client Client) PreviewEstate(ctx context.Context, input EstateInput) ([]PreviewStep, error) {
	var result []PreviewStep
	err := client.Invoke(ctx, "estate_preview", input, &result)
	return result, err
}

// Ingress is a listener and its blue and green targets.
type Ingress struct {
	Listener ObjectID `json:"listener"`
	Blue     ObjectID `json:"blue"`
	Green    ObjectID `json:"green"`
}

// Strategy selects full promotion or staged canary traffic.
type Strategy string

const (
	BlueGreen Strategy = "blue_green"
	Canary    Strategy = "canary"
)

// Rollout assigns green traffic in basis points by ingress at each canary stage.
type Rollout struct {
	Strategy Strategy            `json:"strategy"`
	Stages   []map[string]uint16 `json:"stages,omitempty"`
}

// Release describes the topology, revisions and traffic rollout to plan.
type Release struct {
	Topology      Manifest           `json:"topology"`
	BlueRevision  string             `json:"blue_revision"`
	GreenRevision string             `json:"green_revision"`
	Ingress       map[string]Ingress `json:"ingress"`
	Rollout       Rollout            `json:"rollout"`
}

// WeightedTarget assigns a share of traffic in basis points.
type WeightedTarget struct {
	Target      ObjectID `json:"target"`
	BasisPoints uint16   `json:"basis_points"`
}

// Allocation compares the before and after weights for a listener.
type Allocation struct {
	Ingress ObjectID         `json:"ingress"`
	Before  []WeightedTarget `json:"before"`
	After   []WeightedTarget `json:"after"`
}

// Stage describes one planned traffic and configuration change.
type Stage struct {
	Number         int                   `json:"stage"`
	Promotion      bool                  `json:"promotion"`
	EstateRevision string                `json:"estate_revision"`
	Allocations    map[string]Allocation `json:"allocations"`
	Steps          []PlanStep            `json:"steps"`
}

// ApplicationPlan is the ordered, offline plan for a release.
type ApplicationPlan struct {
	Application   string  `json:"application"`
	BlueRevision  string  `json:"blue_revision"`
	GreenRevision string  `json:"green_revision"`
	Stages        []Stage `json:"stages"`
}

// PlanApplication plans every stage of a release.
func (client Client) PlanApplication(ctx context.Context, release Release) (ApplicationPlan, error) {
	var result ApplicationPlan
	err := client.Invoke(ctx, "application_plan", release, &result)
	return result, err
}
