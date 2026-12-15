// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"errors"
)

// RehearsalInput describes an isolated estate transaction and its baseline.
type RehearsalInput struct {
	Manifest           Manifest         `json:"manifest"`
	Observed           []ObservedObject `json:"observed,omitempty"`
	Reject             *ObjectID        `json:"reject,omitempty"`
	FailVerification   *ObjectID        `json:"fail_verification,omitempty"`
	RollbackAfterApply bool             `json:"rollback_after_apply,omitempty"`
	BlockDrain         bool             `json:"block_drain,omitempty"`
}

// TransactionMode reports the final phase of a virtual transaction.
type TransactionMode string

const (
	TransactionApply      TransactionMode = "apply"
	TransactionRollback   TransactionMode = "rollback"
	TransactionComplete   TransactionMode = "complete"
	TransactionRolledBack TransactionMode = "rolled_back"
)

// FixtureWrite records an attempted mutation or compensation.
type FixtureWrite struct {
	Object    ObjectID `json:"object"`
	Restoring bool     `json:"restoring"`
	Applied   bool     `json:"applied"`
}

// RehearsalResult reports the outcome and final fixture observations.
type RehearsalResult struct {
	Mode     TransactionMode  `json:"mode"`
	Failure  *string          `json:"failure"`
	Pending  []ObjectID       `json:"pending"`
	Writes   []FixtureWrite   `json:"writes"`
	Observed []ObservedObject `json:"observed"`
}

// RehearseEstate exercises the estate coordinator and compensation in memory.
func (client Client) RehearseEstate(ctx context.Context, input RehearsalInput) (RehearsalResult, error) {
	var result RehearsalResult
	err := client.Invoke(ctx, "estate_rehearse", input, &result)
	return result, err
}

// DriverKind selects the read-only management carrier.
type DriverKind string

const (
	ArchiveDriver DriverKind = "archive"
	RESTDriver    DriverKind = "rest"
	SSHDriver     DriverKind = "ssh"
)

// ReadDriver configures an archive, REST, or SSH carrier. Credentials travel
// on the bridge's stdin. A nil VerifyTLS uses certificate verification.
type ReadDriver struct {
	Kind           DriverKind `json:"kind"`
	Path           string     `json:"path,omitempty"`
	Format         string     `json:"format,omitempty"`
	Passphrase     *string    `json:"passphrase,omitempty"`
	Host           string     `json:"host,omitempty"`
	Port           uint16     `json:"port,omitempty"`
	Username       string     `json:"username,omitempty"`
	Password       string     `json:"password,omitempty"`
	VerifyTLS      *bool      `json:"verify_tls,omitempty"`
	TimeoutSeconds float64    `json:"timeout_seconds,omitempty"`
	Tmsh           bool       `json:"tmsh,omitempty"`
	KnownHosts     string     `json:"known_hosts,omitempty"`
}

// ObserveInput describes the typed projection to read from one driver.
type ObserveInput struct {
	Driver ReadDriver `json:"driver"`
	ID     ObjectID   `json:"id"`
	Fields []string   `json:"fields"`
	Writer string     `json:"writer,omitempty"`
}

// ObserveResult contains a projection and the connected writer, if any.
type ObserveResult struct {
	Writer      *string     `json:"writer"`
	Observation Observation `json:"observation"`
}

// Observe reads a managed object projection through the selected driver.
func (client Client) Observe(ctx context.Context, input ObserveInput) (ObserveResult, error) {
	var result ObserveResult
	err := client.Invoke(ctx, "managed_observe", input, &result)
	return result, err
}

// ConnectedEstateInput routes each authority to its own read-only driver.
type ConnectedEstateInput struct {
	Manifest Manifest              `json:"manifest"`
	Drivers  map[string]ReadDriver `json:"drivers"`
}

// DeploymentTarget selects connected authorities or an isolated fixture.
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

// FixtureBackend carries baselines and optional failure injection for a deployment.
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

// DeploymentBlocker identifies a failed preflight check.
type DeploymentBlocker struct {
	ID     *ObjectID `json:"id"`
	Reason string    `json:"reason"`
}

// DeploymentCheck is the coordinator preflight result.
type DeploymentCheck struct {
	Ready    bool                `json:"ready"`
	Blockers []DeploymentBlocker `json:"blockers"`
}

// CheckDeployment checks the proposed changes and their inverses before deployment.
func (client Client) CheckDeployment(ctx context.Context, target DeploymentTarget) (DeploymentCheck, error) {
	if !validDeploymentTarget(target) {
		return DeploymentCheck{}, errors.New("deployment target is required")
	}
	request := target.deploymentRequest()
	var result DeploymentCheck
	err := client.Invoke(ctx, request.check, request.input, &result)
	return result, err
}

// Deploy runs the estate transaction. Unqualified connected changes return an APIError.
func (client Client) Deploy(ctx context.Context, target DeploymentTarget) (RehearsalResult, error) {
	if !validDeploymentTarget(target) {
		return RehearsalResult{}, errors.New("deployment target is required")
	}
	request := target.deploymentRequest()
	var result RehearsalResult
	err := client.Invoke(ctx, request.apply, request.input, &result)
	return result, err
}

// ReadDiagnostic preserves a failed observation and protocol details.
type ReadDiagnostic struct {
	ID       ObjectID `json:"id"`
	Message  string   `json:"message"`
	Class    *string  `json:"class"`
	Delivery *string  `json:"delivery"`
}

// ConnectedPreview includes both the plan and any individual read failures.
type ConnectedPreview struct {
	Steps       []PreviewStep    `json:"steps"`
	Diagnostics []ReadDiagnostic `json:"diagnostics"`
}

// PreviewEstateWithDrivers opens read-only drivers and previews the estate.
func (client Client) PreviewEstateWithDrivers(ctx context.Context, input ConnectedEstateInput) (ConnectedPreview, error) {
	var result ConnectedPreview
	err := client.Invoke(ctx, "estate_preview_drivers", input, &result)
	return result, err
}

// RESTInspection selects a catalogued REST route and its immutable inputs.
// Method is GET, HEAD or OPTIONS. Parameters bind template segments in order.
type RESTInspection struct {
	Driver     ReadDriver        `json:"driver"`
	Method     string            `json:"method"`
	Route      string            `json:"route"`
	Parameters []string          `json:"parameters,omitempty"`
	Query      map[string]string `json:"query,omitempty"`
}

// RESTResponse preserves the native status and repeated headers.
// Body is a JSON value, UTF-8 string or base64 string, as indicated by Encoding.
// JSON and text replies also carry their original bytes in BodyBytes.
type RESTResponse struct {
	Status    uint16          `json:"status"`
	Headers   [][2]string     `json:"headers"`
	Encoding  string          `json:"encoding"`
	Body      json.RawMessage `json:"body"`
	BodyBytes []byte          `json:"body_base64,omitempty"`
}

// InspectREST sends a read-only request to a catalogued REST endpoint.
func (client Client) InspectREST(ctx context.Context, input RESTInspection) (RESTResponse, error) {
	var result RESTResponse
	err := client.Invoke(ctx, "rest_inspect", input, &result)
	return result, err
}

// Estate binds a deployment target to its coordinator.
type Estate struct {
	client Client
	target DeploymentTarget
}

// Estate binds the client to a fixture or connected deployment target.
func (client Client) Estate(target DeploymentTarget) Estate {
	return Estate{client: client, target: target}
}

// Preview observes the connected authorities or uses the fixture's baseline.
func (estate Estate) Preview(ctx context.Context) (ConnectedPreview, error) {
	switch target := estate.target.(type) {
	case ConnectedEstateInput:
		return estate.client.PreviewEstateWithDrivers(ctx, target)
	case *ConnectedEstateInput:
		if target != nil {
			return estate.client.PreviewEstateWithDrivers(ctx, *target)
		}
	case FixtureBackend:
		steps, err := estate.client.PreviewEstate(ctx, EstateInput{Manifest: target.Manifest, Observed: target.Observed})
		return ConnectedPreview{Steps: steps}, err
	case *FixtureBackend:
		if target != nil {
			return estate.client.Estate(*target).Preview(ctx)
		}
	}
	return ConnectedPreview{}, errors.New("deployment target is required")
}

// Check checks all forward and inverse steps against the bound target.
func (estate Estate) Check(ctx context.Context) (DeploymentCheck, error) {
	return estate.client.CheckDeployment(ctx, estate.target)
}

// Deploy runs the coordinator against the bound target.
func (estate Estate) Deploy(ctx context.Context) (RehearsalResult, error) {
	return estate.client.Deploy(ctx, estate.target)
}
