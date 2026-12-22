// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package estate previews and deploys the manifest of an estate: the objects
// that each authority must have. A preview compares the manifest with
// observations or with the reads of a driver. A rehearsal runs a deployment and
// its rollback on a fixture in memory.
package estate

import (
	"context"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

// RehearsalInput is a manifest and the state from which a rehearsal starts.
// Reject and FailVerification name an object at which to simulate a failure.
// BlockDrain stops the simulated drain of connections. Agents has the secret map
// of the agent for each authority. The rehearsal then refuses a secret that its
// agent does not supply. If Agents is nil, it accepts each secret.
type RehearsalInput struct {
	Manifest           Manifest         `json:"manifest"`
	Observed           []ObservedObject `json:"observed,omitempty"`
	Reject             *model.ObjectID  `json:"reject,omitempty"`
	FailVerification   *model.ObjectID  `json:"fail_verification,omitempty"`
	RollbackAfterApply bool             `json:"rollback_after_apply,omitempty"`
	BlockDrain         bool             `json:"block_drain,omitempty"`

	Agents map[string]*secret.SecretMap `json:"agents"`
}

// TransactionMode is the phase that a transaction reached.
type TransactionMode string

const (
	TransactionApply      TransactionMode = "apply"
	TransactionRollback   TransactionMode = "rollback"
	TransactionComplete   TransactionMode = "complete"
	TransactionRolledBack TransactionMode = "rolled_back"
)

// FixtureWrite is one write that the transaction tried. Restoring is true for a
// write that puts back an earlier state. Applied is false if the fixture
// refused it.
type FixtureWrite struct {
	Object    model.ObjectID `json:"object"`
	Restoring bool           `json:"restoring"`
	Applied   bool           `json:"applied"`
}

// RehearsalResult is the result of a rehearsal. Pending lists the objects that
// the rehearsal did not put back.
type RehearsalResult struct {
	Mode     TransactionMode  `json:"mode"`
	Failure  *string          `json:"failure"`
	Pending  []model.ObjectID `json:"pending"`
	Writes   []FixtureWrite   `json:"writes"`
	Observed []ObservedObject `json:"observed"`
}

// RehearseEstate runs a deployment and its rollback in memory. It does not
// connect to a device.
func RehearseEstate(ctx context.Context, client bigip.Client, input RehearsalInput) (RehearsalResult, error) {
	var result RehearsalResult
	err := client.Invoke(ctx, "estate_rehearse", input, &result)
	return result, err
}

// FixtureBackend runs a deployment in memory. See RehearsalInput for the
// failures that it can simulate.
type FixtureBackend RehearsalInput

// DeploymentBlocker is one reason why a deployment is not safe. ID is nil if
// the reason applies to the full estate.
type DeploymentBlocker struct {
	ID     *model.ObjectID `json:"id"`
	Reason string          `json:"reason"`
}

// DeploymentCheck is the result of the checks before a deployment.
type DeploymentCheck struct {
	Ready    bool                `json:"ready"`
	Blockers []DeploymentBlocker `json:"blockers"`
}

// CheckDeployment examines each change and its inverse on the fixture, and does
// not apply them.
func CheckDeployment(ctx context.Context, client bigip.Client, fixture FixtureBackend) (DeploymentCheck, error) {
	var result DeploymentCheck
	err := client.Invoke(ctx, "estate_check_fixture", fixture, &result)
	return result, err
}

// Deploy runs the transaction on the fixture.
func Deploy(ctx context.Context, client bigip.Client, fixture FixtureBackend) (RehearsalResult, error) {
	var result RehearsalResult
	err := client.Invoke(ctx, "estate_deploy_fixture", fixture, &result)
	return result, err
}

// ReadDiagnostic is a failed read, classified by the shared error taxonomy.
type ReadDiagnostic struct {
	ID       model.ObjectID `json:"id"`
	Code     string         `json:"code"`
	Message  string         `json:"message"`
	Class    *string        `json:"class"`
	Delivery *string        `json:"delivery"`
}

// ConnectedPreview is an estate preview and the reads that failed.
type ConnectedPreview struct {
	Steps       []PreviewStep    `json:"steps"`
	Diagnostics []ReadDiagnostic `json:"diagnostics"`
}
