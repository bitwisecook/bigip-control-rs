// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package estate

import (
	"context"
	"encoding/json"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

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
	ID       model.ObjectID   `json:"id"`
	Desired  json.RawMessage  `json:"desired"`
	Requires []model.ObjectID `json:"requires,omitempty"`
	Borrowed bool             `json:"borrowed,omitempty"`
}

// ServingPath connects a listener to the DNS member that publishes it.
type ServingPath struct {
	Name      string         `json:"name"`
	Listener  model.ObjectID `json:"listener"`
	DNSMember model.ObjectID `json:"dns_member"`
}

// Manifest is the topology of an application and the objects that it must have.
// Publication is the object that sends clients to the sites.
type Manifest struct {
	Application string               `json:"application"`
	Revision    string               `json:"revision"`
	Authorities map[string]Authority `json:"authorities"`
	Sites       []ServingPath        `json:"sites"`
	Publication model.ObjectID       `json:"publication"`
	Objects     []EstateObject       `json:"objects"`
}

// ObservedObject is an object and its observation.
type ObservedObject struct {
	ID          model.ObjectID    `json:"id"`
	Observation model.Observation `json:"observation"`
}

// EstateInput is a manifest and the observations to compare with it.
type EstateInput struct {
	Manifest Manifest         `json:"manifest"`
	Observed []ObservedObject `json:"observed,omitempty"`
}

// PlanStep is one object of a plan. Activation means that the step sends
// traffic to the object.
type PlanStep struct {
	ID         model.ObjectID   `json:"id"`
	Requires   []model.ObjectID `json:"requires"`
	Activation bool             `json:"activation"`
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
func PreviewEstate(ctx context.Context, client bigip.Client, input EstateInput) ([]PreviewStep, error) {
	var result []PreviewStep
	err := client.Invoke(ctx, "estate_preview", input, &result)
	return result, err
}

// EstateSecrets returns the secrets that the agent of each authority must
// supply. It does not open a connection. Before a deployment, use
// secret.SecretAgent.Check on the agent for each of them.
func EstateSecrets(ctx context.Context, client bigip.Client, manifest Manifest) (map[string][]secret.SecretToken, error) {
	input := struct {
		Manifest Manifest `json:"manifest"`
	}{manifest}
	var secrets map[string][]secret.SecretToken
	err := client.Invoke(ctx, "estate_secrets", input, &secrets)
	return secrets, err
}
