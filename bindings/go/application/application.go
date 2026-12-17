// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package application plans the stages of a release: a change from the blue
// revision of an application to the green one, at once or in canary stages.
package application

import (
	"context"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

// Ingress is a listener and the blue and green targets that can serve it.
type Ingress struct {
	Listener model.ObjectID `json:"listener"`
	Blue     model.ObjectID `json:"blue"`
	Green    model.ObjectID `json:"green"`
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
	Topology      estate.Manifest    `json:"topology"`
	BlueRevision  string             `json:"blue_revision"`
	GreenRevision string             `json:"green_revision"`
	Ingress       map[string]Ingress `json:"ingress"`
	Rollout       Rollout            `json:"rollout"`
}

// WeightedTarget is a target and its share of traffic. A share of 10,000 basis
// points is all the traffic.
type WeightedTarget struct {
	Target      model.ObjectID `json:"target"`
	BasisPoints uint16         `json:"basis_points"`
}

// Allocation is the traffic of a listener before and after a stage.
type Allocation struct {
	Ingress model.ObjectID   `json:"ingress"`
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
	Steps          []estate.PlanStep     `json:"steps"`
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
func PlanApplication(ctx context.Context, client bigip.Client, release Release) (ApplicationPlan, error) {
	var result ApplicationPlan
	err := client.Invoke(ctx, "application_plan", release, &result)
	return result, err
}
