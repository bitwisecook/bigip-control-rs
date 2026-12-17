// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
)

// RehearsalInput is a manifest and the state from which a rehearsal starts.
// Reject and FailVerification name an object at which to simulate a failure.
// BlockDrain stops the simulated drain of connections. Agents has the secret map
// of the agent for each authority. The rehearsal then refuses a secret that its
// agent does not supply. If Agents is nil, it accepts each secret.
type RehearsalInput struct {
	Manifest           Manifest         `json:"manifest"`
	Observed           []ObservedObject `json:"observed,omitempty"`
	Reject             *ObjectID        `json:"reject,omitempty"`
	FailVerification   *ObjectID        `json:"fail_verification,omitempty"`
	RollbackAfterApply bool             `json:"rollback_after_apply,omitempty"`
	BlockDrain         bool             `json:"block_drain,omitempty"`

	Agents map[string]*SecretMap `json:"agents"`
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
	Object    ObjectID `json:"object"`
	Restoring bool     `json:"restoring"`
	Applied   bool     `json:"applied"`
}

// RehearsalResult is the result of a rehearsal. Pending lists the objects that
// the rehearsal did not put back.
type RehearsalResult struct {
	Mode     TransactionMode  `json:"mode"`
	Failure  *string          `json:"failure"`
	Pending  []ObjectID       `json:"pending"`
	Writes   []FixtureWrite   `json:"writes"`
	Observed []ObservedObject `json:"observed"`
}

// RehearseEstate runs a deployment and its rollback in memory. It does not
// connect to a device.
func (client Client) RehearseEstate(ctx context.Context, input RehearsalInput) (RehearsalResult, error) {
	var result RehearsalResult
	err := client.Invoke(ctx, "estate_rehearse", input, &result)
	return result, err
}

// DriverKind selects how the library reads the configuration.
type DriverKind string

const (
	ArchiveDriver DriverKind = "archive"
	RESTDriver    DriverKind = "rest"
	SSHDriver     DriverKind = "ssh"
)

// ReadDriver selects an archive, or a device over REST or SSH. The bridge gets
// the credentials on its standard input, thus they do not appear in its
// arguments.
//
// If VerifyTLS is nil, the driver validates the certificate. If Port is zero,
// the driver uses 443 for REST and 22 for SSH. If TimeoutSeconds is zero, the
// limit of a REST read is 30 seconds.
//
// Secrets gets the value of a SecretToken immediately before
// [Adaptor.WriteSecret] sends it. It is for a device, and not for an archive.
//
// Transport sends the REST requests of the library in this process. Then Host
// and Port are only for the URL, and the other connection fields have no effect.
// See [RESTOver]. Set TransportVerifiesTLS if Transport verifies the certificate
// of the appliance. The library sends a secret only through a transport that
// does, because another host could read it.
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

	Secrets              SecretResolver    `json:"-"`
	Transport            http.RoundTripper `json:"-"`
	TransportVerifiesTLS bool              `json:"-"`
}

// String returns the fields without the password, the passphrase, the resolver
// and the transport.
func (driver ReadDriver) String() string {
	type fields ReadDriver
	driver.Password, driver.Passphrase, driver.Secrets, driver.Transport = "", nil, nil, nil
	return fmt.Sprintf("%+v", fields(driver))
}

// GoString returns the same text as String.
func (driver ReadDriver) GoString() string { return driver.String() }

// ObserveInput selects an object and the fields to read. If Writer is set, the
// driver must be connected to that device.
type ObserveInput struct {
	Driver ReadDriver `json:"driver"`
	ID     ObjectID   `json:"id"`
	Fields []string   `json:"fields"`
	Writer string     `json:"writer,omitempty"`
}

// ObserveResult is an observation and the identity of the device. Writer is nil
// for an archive.
type ObserveResult struct {
	Writer      *string     `json:"writer"`
	Observation Observation `json:"observation"`
}

// Observe reads some fields of one object. Examine the state of the observation
// before you use its value.
func (client Client) Observe(ctx context.Context, input ObserveInput) (ObserveResult, error) {
	var result ObserveResult
	driver := input.Driver
	input.Driver.Transport = nil
	err := client.invokeOn(ctx, driver, "managed_observe", input, &result)
	return result, err
}

// ConnectedEstateInput gives each authority its own read-only driver.
type ConnectedEstateInput struct {
	Manifest Manifest              `json:"manifest"`
	Drivers  map[string]ReadDriver `json:"drivers"`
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
	ID     *ObjectID `json:"id"`
	Reason string    `json:"reason"`
}

// DeploymentCheck is the result of the checks before a deployment.
type DeploymentCheck struct {
	Ready    bool                `json:"ready"`
	Blockers []DeploymentBlocker `json:"blockers"`
}

// CheckDeployment examines each change and its inverse, and does not apply
// them. Connected authorities always have a blocker, because the library does
// not write to a device.
func (client Client) CheckDeployment(ctx context.Context, target DeploymentTarget) (DeploymentCheck, error) {
	if !validDeploymentTarget(target) {
		return DeploymentCheck{}, errors.New("deployment target is required")
	}
	request := target.deploymentRequest()
	var result DeploymentCheck
	err := client.Invoke(ctx, request.check, request.input, &result)
	return result, err
}

// Deploy runs the transaction on a fixture. For connected authorities it
// returns an APIError with code deployment_blocked, because the library does
// not write to a device.
func (client Client) Deploy(ctx context.Context, target DeploymentTarget) (RehearsalResult, error) {
	if !validDeploymentTarget(target) {
		return RehearsalResult{}, errors.New("deployment target is required")
	}
	request := target.deploymentRequest()
	var result RehearsalResult
	err := client.Invoke(ctx, request.apply, request.input, &result)
	return result, err
}

// ReadDiagnostic is a read that failed. Class and Delivery are nil if the
// driver did not report them.
type ReadDiagnostic struct {
	ID       ObjectID `json:"id"`
	Message  string   `json:"message"`
	Class    *string  `json:"class"`
	Delivery *string  `json:"delivery"`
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
func (client Client) PreviewEstateWithDrivers(ctx context.Context, input ConnectedEstateInput) (ConnectedPreview, error) {
	var result ConnectedPreview
	err := client.Invoke(ctx, "estate_preview_drivers", input, &result)
	return result, err
}

// RESTInspection selects a REST route from the catalogue. Method is GET, HEAD
// or OPTIONS. Parameters replace the template segments, in order.
type RESTInspection struct {
	Driver     ReadDriver        `json:"driver"`
	Method     string            `json:"method"`
	Route      string            `json:"route"`
	Parameters []string          `json:"parameters,omitempty"`
	Query      map[string]string `json:"query,omitempty"`
}

// RESTResponse is the reply of the device. Headers can contain the same name
// more than once. Encoding tells if Body is a JSON value, a UTF-8 string or a
// base64 string. For JSON and text, BodyBytes holds the original bytes.
type RESTResponse struct {
	Status    uint16          `json:"status"`
	Headers   [][2]string     `json:"headers"`
	Encoding  string          `json:"encoding"`
	Body      json.RawMessage `json:"body"`
	BodyBytes []byte          `json:"body_base64,omitempty"`
}

// InspectREST sends one read-only request to a route in the catalogue.
func (client Client) InspectREST(ctx context.Context, input RESTInspection) (RESTResponse, error) {
	var result RESTResponse
	driver := input.Driver
	input.Driver.Transport = nil
	err := client.invokeOn(ctx, driver, "rest_inspect", input, &result)
	return result, err
}

// Estate is a deployment target together with the client that runs it.
type Estate struct {
	client Client
	// fmt cannot call ReadDriver.String through a field that is not exported,
	// and would show the passwords of the drivers. See sealed.
	target *sealed[DeploymentTarget]
}

// Estate returns an estate for a target. It does not open a connection.
func (client Client) Estate(target DeploymentTarget) Estate {
	return Estate{client: client, target: seal(target)}
}

// deployment returns the target of the estate.
func (estate Estate) deployment() DeploymentTarget { return estate.target.get() }

// Preview compares the manifest with the connected authorities, or with the
// observations of the fixture.
func (estate Estate) Preview(ctx context.Context) (ConnectedPreview, error) {
	switch target := estate.deployment().(type) {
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

// Secrets returns the secrets that the agent of each authority must supply. See
// Client.EstateSecrets.
func (estate Estate) Secrets(ctx context.Context) (map[string][]SecretToken, error) {
	switch target := estate.deployment().(type) {
	case ConnectedEstateInput:
		return estate.client.EstateSecrets(ctx, target.Manifest)
	case FixtureBackend:
		return estate.client.EstateSecrets(ctx, target.Manifest)
	case *ConnectedEstateInput:
		if target != nil {
			return estate.client.EstateSecrets(ctx, target.Manifest)
		}
	case *FixtureBackend:
		if target != nil {
			return estate.client.EstateSecrets(ctx, target.Manifest)
		}
	}
	return nil, errors.New("deployment target is required")
}

// Check examines each change and its inverse. It does not apply them.
func (estate Estate) Check(ctx context.Context) (DeploymentCheck, error) {
	return estate.client.CheckDeployment(ctx, estate.deployment())
}

// Deploy runs the transaction on the target. See Client.Deploy for the limits.
func (estate Estate) Deploy(ctx context.Context) (RehearsalResult, error) {
	return estate.client.Deploy(ctx, estate.deployment())
}
