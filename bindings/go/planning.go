// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
)

// ObjectKind is the kind of an object in an estate.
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

// ObjectID identifies an object in an estate. Name is usually a full path.
type ObjectID struct {
	Authority string     `json:"authority"`
	Partition string     `json:"partition"`
	Kind      ObjectKind `json:"kind"`
	Name      string     `json:"name"`
}

// AuthorityKind is the type of configuration that an authority owns.
type AuthorityKind string

const (
	LTMAuthority      AuthorityKind = "ltm"
	DNSAuthority      AuthorityKind = "dns"
	WAFAuthority      AuthorityKind = "waf"
	FirewallAuthority AuthorityKind = "firewall"
)

// Authority is the one device that writes a configuration, and the members that
// share it. Writer is the identity of that device.
type Authority struct {
	Kind    AuthorityKind `json:"kind"`
	Writer  string        `json:"writer"`
	Members []string      `json:"members"`
}

// EstateObject is an object and the configuration that it must have. Desired
// holds JSON fields for its kind. Borrowed means that the estate uses the
// object but does not own it.
type EstateObject struct {
	ID       ObjectID        `json:"id"`
	Desired  json.RawMessage `json:"desired"`
	Requires []ObjectID      `json:"requires,omitempty"`
	Borrowed bool            `json:"borrowed,omitempty"`
}

// ServingPath connects a listener to the DNS member that publishes it.
type ServingPath struct {
	Name      string   `json:"name"`
	Listener  ObjectID `json:"listener"`
	DNSMember ObjectID `json:"dns_member"`
}

// Manifest is the topology of an application and the objects that it must have.
// Publication is the object that sends clients to the sites.
type Manifest struct {
	Application string               `json:"application"`
	Revision    string               `json:"revision"`
	Authorities map[string]Authority `json:"authorities"`
	Sites       []ServingPath        `json:"sites"`
	Publication ObjectID             `json:"publication"`
	Objects     []EstateObject       `json:"objects"`
}

// ObservationState tells what one read established. Absent and VersionedAbsent
// are proof that the object does not exist. Unknown is not. No driver reports
// Absent or VersionedAbsent. Only VersionedAbsent lets a plan create the object.
type ObservationState string

const (
	Absent          ObservationState = "absent"
	VersionedAbsent ObservationState = "versioned_absent"
	Present         ObservationState = "present"
	Unknown         ObservationState = "unknown"
)

// Observation is the result of one read of an object. Present must have a
// Value. Restorable means that Value is sufficient to put the object back.
type Observation struct {
	State      ObservationState `json:"state"`
	Revision   string           `json:"revision,omitempty"`
	Owner      *string          `json:"owner,omitempty"`
	Value      json.RawMessage  `json:"value,omitempty"`
	Restorable bool             `json:"restorable"`
}

// ObservedObject is an object and its observation.
type ObservedObject struct {
	ID          ObjectID    `json:"id"`
	Observation Observation `json:"observation"`
}

// EstateInput is a manifest and the observations to compare with it.
type EstateInput struct {
	Manifest Manifest         `json:"manifest"`
	Observed []ObservedObject `json:"observed,omitempty"`
}

// PlanStep is one object of a plan. Activation means that the step sends
// traffic to the object.
type PlanStep struct {
	ID         ObjectID   `json:"id"`
	Requires   []ObjectID `json:"requires"`
	Activation bool       `json:"activation"`
}

// PreviewAction is what a step must do to the observed object.
type PreviewAction string

const (
	Create           PreviewAction = "create"
	Update           PreviewAction = "update"
	AlreadySatisfied PreviewAction = "already_satisfied"
	Blocked          PreviewAction = "blocked"
)

// PreviewStep is a step and its action. Reason says why a step is blocked.
type PreviewStep struct {
	PlanStep
	Action PreviewAction `json:"action"`
	Reason *string       `json:"reason"`
}

// PreviewEstate compares observations with a manifest. If an observation is
// missing, the step and those that depend on it are blocked. It does not
// connect to a device.
func (client Client) PreviewEstate(ctx context.Context, input EstateInput) ([]PreviewStep, error) {
	var result []PreviewStep
	err := client.Invoke(ctx, "estate_preview", input, &result)
	return result, err
}

// Ingress is a listener and the blue and green targets that can serve it.
type Ingress struct {
	Listener ObjectID `json:"listener"`
	Blue     ObjectID `json:"blue"`
	Green    ObjectID `json:"green"`
}

// Strategy selects one change to green, or a change in stages.
type Strategy string

const (
	BlueGreen Strategy = "blue_green"
	Canary    Strategy = "canary"
)

// Rollout sets the green share of traffic for each canary stage. Each stage
// maps an ingress name to basis points, and 10,000 is all the traffic.
type Rollout struct {
	Strategy Strategy            `json:"strategy"`
	Stages   []map[string]uint16 `json:"stages,omitempty"`
}

// Release is the topology, the revisions and the rollout to plan.
type Release struct {
	Topology      Manifest           `json:"topology"`
	BlueRevision  string             `json:"blue_revision"`
	GreenRevision string             `json:"green_revision"`
	Ingress       map[string]Ingress `json:"ingress"`
	Rollout       Rollout            `json:"rollout"`
}

// WeightedTarget is a target and its share of traffic. A share of 10,000 basis
// points is all the traffic.
type WeightedTarget struct {
	Target      ObjectID `json:"target"`
	BasisPoints uint16   `json:"basis_points"`
}

// Allocation is the traffic of a listener before and after a stage.
type Allocation struct {
	Ingress ObjectID         `json:"ingress"`
	Before  []WeightedTarget `json:"before"`
	After   []WeightedTarget `json:"after"`
}

// Stage is one step of a rollout. Promotion means that the stage completes the
// change to green.
type Stage struct {
	Number         int                   `json:"stage"`
	Promotion      bool                  `json:"promotion"`
	EstateRevision string                `json:"estate_revision"`
	Allocations    map[string]Allocation `json:"allocations"`
	Steps          []PlanStep            `json:"steps"`
}

// ApplicationPlan is the stages of a release, in order.
type ApplicationPlan struct {
	Application   string  `json:"application"`
	BlueRevision  string  `json:"blue_revision"`
	GreenRevision string  `json:"green_revision"`
	Stages        []Stage `json:"stages"`
}

// PlanApplication plans the stages of a release. It does not connect to a
// device.
func (client Client) PlanApplication(ctx context.Context, release Release) (ApplicationPlan, error) {
	var result ApplicationPlan
	err := client.Invoke(ctx, "application_plan", release, &result)
	return result, err
}
