// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package estate previews and deploys the manifest of an estate: the objects
// that each authority must have. A preview compares the manifest with
// observations or with the reads of a driver. A rehearsal runs a deployment and
// its rollback on a fixture in memory.
package estate

import (
	"context"
	"errors"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/seal"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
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

// ConnectedEstateInput gives each authority its own read-only driver.
type ConnectedEstateInput struct {
	Manifest Manifest                        `json:"manifest"`
	Drivers  map[string]transport.ReadDriver `json:"drivers"`
}

// DeploymentTarget is a ConnectedEstateInput or a FixtureBackend.
type DeploymentTarget interface {
	deploymentRequest() deploymentRequest
}

type deploymentRequest struct {
	check string
	apply string
	input any
}

func (input ConnectedEstateInput) deploymentRequest() deploymentRequest {
	return deploymentRequest{"estate_check_deployment", "estate_deploy", input}
}

// FixtureBackend runs a deployment in memory. See RehearsalInput for the
// failures that it can simulate.
type FixtureBackend RehearsalInput

func validDeploymentTarget(target DeploymentTarget) bool {
	switch value := target.(type) {
	case *ConnectedEstateInput:
		return value != nil
	case *FixtureBackend:
		return value != nil
	default:
		return value != nil
	}
}

func (input FixtureBackend) deploymentRequest() deploymentRequest {
	return deploymentRequest{"estate_check_fixture", "estate_deploy_fixture", input}
}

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

// CheckDeployment examines each change and its inverse, and does not apply
// them. Connected authorities always have a blocker, because the library does
// not write to a device.
func CheckDeployment(ctx context.Context, client bigip.Client, target DeploymentTarget) (DeploymentCheck, error) {
	if !validDeploymentTarget(target) {
		return DeploymentCheck{}, errors.New("deployment target is required")
	}
	request := target.deploymentRequest()
	var result DeploymentCheck
	err := client.Invoke(ctx, request.check, request.input, &result)
	return result, err
}

// Deploy runs the transaction on a fixture. For connected authorities it
// returns a [bigip.APIError] with code deployment_blocked, because the library
// does not write to a device.
func Deploy(ctx context.Context, client bigip.Client, target DeploymentTarget) (RehearsalResult, error) {
	if !validDeploymentTarget(target) {
		return RehearsalResult{}, errors.New("deployment target is required")
	}
	request := target.deploymentRequest()
	var result RehearsalResult
	err := client.Invoke(ctx, request.apply, request.input, &result)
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

// PreviewEstateWithDrivers reads each authority through its driver and compares
// the result with the manifest. If a driver cannot connect or a read fails, the
// steps that depend on it are blocked. No driver reports an owner or proves
// absence, so an object that differs or is not there is also blocked.
func PreviewEstateWithDrivers(ctx context.Context, client bigip.Client, input ConnectedEstateInput) (ConnectedPreview, error) {
	var result ConnectedPreview
	err := client.Invoke(ctx, "estate_preview_drivers", input, &result)
	return result, err
}

// Estate is a deployment target together with the client that runs it.
type Estate struct {
	client bigip.Client
	// fmt cannot call ReadDriver.String through a field that is not exported,
	// and would show the passwords of the drivers. See seal.Sealed.
	target *seal.Sealed[DeploymentTarget]
}

// New returns an estate for a target. It does not open a connection.
func New(client bigip.Client, target DeploymentTarget) Estate {
	return Estate{client: client, target: seal.New(target)}
}

// deployment returns the target of the estate.
func (estate Estate) deployment() DeploymentTarget { return estate.target.Get() }

// Preview compares the manifest with the connected authorities, or with the
// observations of the fixture.
func (estate Estate) Preview(ctx context.Context) (ConnectedPreview, error) {
	switch target := estate.deployment().(type) {
	case ConnectedEstateInput:
		return PreviewEstateWithDrivers(ctx, estate.client, target)
	case *ConnectedEstateInput:
		if target != nil {
			return PreviewEstateWithDrivers(ctx, estate.client, *target)
		}
	case FixtureBackend:
		steps, err := PreviewEstate(ctx, estate.client, EstateInput{Manifest: target.Manifest, Observed: target.Observed})
		return ConnectedPreview{Steps: steps}, err
	case *FixtureBackend:
		if target != nil {
			return New(estate.client, *target).Preview(ctx)
		}
	}
	return ConnectedPreview{}, errors.New("deployment target is required")
}

// Secrets returns the secrets that the agent of each authority must supply. See
// EstateSecrets.
func (estate Estate) Secrets(ctx context.Context) (map[string][]secret.SecretToken, error) {
	switch target := estate.deployment().(type) {
	case ConnectedEstateInput:
		return EstateSecrets(ctx, estate.client, target.Manifest)
	case FixtureBackend:
		return EstateSecrets(ctx, estate.client, target.Manifest)
	case *ConnectedEstateInput:
		if target != nil {
			return EstateSecrets(ctx, estate.client, target.Manifest)
		}
	case *FixtureBackend:
		if target != nil {
			return EstateSecrets(ctx, estate.client, target.Manifest)
		}
	}
	return nil, errors.New("deployment target is required")
}

// Check examines each change and its inverse. It does not apply them.
func (estate Estate) Check(ctx context.Context) (DeploymentCheck, error) {
	return CheckDeployment(ctx, estate.client, estate.deployment())
}

// Deploy runs the transaction on the target. See the function Deploy for the
// limits.
func (estate Estate) Deploy(ctx context.Context) (RehearsalResult, error) {
	return Deploy(ctx, estate.client, estate.deployment())
}
