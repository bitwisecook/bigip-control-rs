// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"fmt"
)

// DeclaredResource is one object of an application. Kind is a REST kind, such
// as tm:ltm:pool. Properties has the name of the object, or its path below the
// application, and its other REST properties. A field for a secret, such as
// password, contains a token such as {"secret": "name"} and not a value.
type DeclaredResource struct {
	Kind       string
	Properties map[string]any
	// Settings can have fromData and serviceDiscovery. It can be nil.
	Settings map[string]any
}

// MarshalJSON returns the form that the device accepts.
func (resource DeclaredResource) MarshalJSON() ([]byte, error) {
	message, err := declaredSettings(resource.Settings, "kind", "properties")
	if err != nil {
		return nil, err
	}
	message["kind"] = resource.Kind
	message["properties"] = resource.Properties
	return json.Marshal(message)
}

// declaredSettings copies the settings. It refuses the fields that are not settings.
func declaredSettings(settings map[string]any, fields ...string) (map[string]any, error) {
	for _, field := range fields {
		if _, found := settings[field]; found {
			return nil, invalidDeclaration("setting", "field", field, "is not a setting")
		}
	}
	message := make(map[string]any, len(settings)+len(fields))
	for name, value := range settings {
		message[name] = value
	}
	return message, nil
}

// Declaration has all the objects of one application of the BIG-IP 21.1
// Declarative API.
type Declaration struct {
	// Application is a path such as /Common/shop.
	Application ObjectPath
	Resources   []DeclaredResource
	// Settings has the other fields that the Declarative API accepts for an
	// application. It can be nil.
	Settings map[string]any
}

// MarshalJSON returns the form that the device accepts.
func (declaration Declaration) MarshalJSON() ([]byte, error) {
	path, err := ParseObjectPath(string(declaration.Application))
	if err != nil {
		return nil, invalidDeclaration("path", "path", string(declaration.Application), "is not an object path")
	}
	if path.Folder() != Folder("/"+string(path.Folder().Partition())) {
		return nil, invalidDeclaration("path", "path", string(path), "is not an application path such as /Common/shop")
	}
	message, err := declaredSettings(declaration.Settings, "name", "partition", "resources")
	if err != nil {
		return nil, err
	}
	message["name"] = path.Name()
	message["partition"] = path.Folder().Partition()
	message["resources"] = append([]DeclaredResource{}, declaration.Resources...)
	return json.Marshal(message)
}

// DeclaredAction is the request that a plan makes.
type DeclaredAction string

const (
	DeclaredCreate  DeclaredAction = "create"
	DeclaredReplace DeclaredAction = "replace"
	DeclaredDelete  DeclaredAction = "delete"
	// DeclaredUnchanged sends no request.
	DeclaredUnchanged DeclaredAction = "unchanged"
)

// DeclaredResourceAction is what a plan does to one object.
type DeclaredResourceAction string

const (
	DeclaredAdd    DeclaredResourceAction = "add"
	DeclaredUpdate DeclaredResourceAction = "update"
	DeclaredRemove DeclaredResourceAction = "remove"
	DeclaredKeep   DeclaredResourceAction = "keep"
)

// DeclaredMember is the kind and the name of an object in an application.
type DeclaredMember struct {
	Kind string `json:"kind"`
	Name string `json:"name"`
}

// DeclaredChange is what a plan does to one object. Properties are the names of
// the properties that an update changes.
type DeclaredChange struct {
	DeclaredMember
	Action     DeclaredResourceAction `json:"action"`
	Properties []string               `json:"properties"`
}

// DeclaredPlan is the difference between two declarations of one application.
// It does not prove that a device will accept the desired declaration.
//
// For the plan that goes back, call [Client.PlanDeclared] with Desired and
// Previous exchanged.
type DeclaredPlan struct {
	Application ObjectPath
	Action      DeclaredAction
	// Changes has the desired objects in their order, and then the objects to
	// remove.
	Changes  []DeclaredChange
	Previous *Declaration
	Desired  *Declaration
}

// DeclaredApplications are the paths of the applications, and the device that
// reported them.
type DeclaredApplications struct {
	Device       DeviceIdentity `json:"device"`
	Applications []ObjectPath   `json:"applications"`
}

// ObservedResource is an object that the device reports. Properties includes
// defaults and read-only fields.
type ObservedResource struct {
	Kind       string                     `json:"kind"`
	Path       ObjectPath                 `json:"path"`
	Properties map[string]json.RawMessage `json:"properties"`
}

// ObservedApplication is an application as the device reports it now. It is not
// the declaration that made the application. It shows a later change to an
// object, and can include objects that the device made.
type ObservedApplication struct {
	Application ObjectPath                 `json:"application"`
	Resources   []ObservedResource         `json:"resources"`
	Settings    map[string]json.RawMessage `json:"settings"`
	// Incomplete means that the device could not list the objects. The driver
	// read only the declared objects, so other objects can exist.
	Incomplete bool `json:"incomplete"`
}

// DeclaredApplicationRead is one application and the device that reported it.
// Application is nil if it does not exist.
type DeclaredApplicationRead struct {
	Device      DeviceIdentity       `json:"device"`
	Application *ObservedApplication `json:"application"`
}

// DeclaredDoubt is why a read did not confirm a declared property.
type DeclaredDoubt string

const (
	// DeclaredNotReported means that the read does not contain the property. The
	// device ignores a property that it does not know.
	DeclaredNotReported DeclaredDoubt = "not_reported"
	// DeclaredDifferent means that the read has a different value.
	DeclaredDifferent DeclaredDoubt = "different"
	// DeclaredAdditional means that the read has all the declared entries and
	// also other entries.
	DeclaredAdditional DeclaredDoubt = "additional"
	// DeclaredKept means that the replacement omits the property, and the read
	// still has the previous value. This value can also be the default.
	DeclaredKept DeclaredDoubt = "kept"
)

// DeclaredUnconfirmed is a declared property that a read did not confirm.
type DeclaredUnconfirmed struct {
	DeclaredMember
	Property string        `json:"property"`
	Doubt    DeclaredDoubt `json:"doubt"`
}

// DeclaredComparison is the difference between a declaration and what the
// device reports.
type DeclaredComparison struct {
	// Missing are declared objects that the device does not report.
	Missing []DeclaredMember `json:"missing"`
	// Unexpected are reported objects that are not in the declaration. The
	// device makes some objects itself, for example a node for a pool member.
	Unexpected  []DeclaredMember      `json:"unexpected"`
	Unconfirmed []DeclaredUnconfirmed `json:"unconfirmed"`
	// Incomplete means that the device could not list the objects. Then
	// Unexpected is empty, but other objects can exist.
	Incomplete bool `json:"incomplete"`
}

// Confirmed reports whether the read confirmed all the declaration and the
// device listed no other object.
func (comparison DeclaredComparison) Confirmed() bool {
	return !comparison.Incomplete && len(comparison.Missing)+len(comparison.Unexpected)+len(comparison.Unconfirmed) == 0
}

// DeclaredReason is why a plan cannot run now.
type DeclaredReason string

const (
	// DeclaredUnqualified means that no test has proved a write on this device
	// and build.
	DeclaredUnqualified DeclaredReason = "unqualified"
	DeclaredExists      DeclaredReason = "exists"
	DeclaredAbsent      DeclaredReason = "absent"
	// DeclaredMissingPartition means that the device would make the partition,
	// and keep it after a deletion.
	DeclaredMissingPartition DeclaredReason = "missing_partition"
	// DeclaredMissingResource means that the application does not have an object
	// of the previous declaration.
	DeclaredMissingResource DeclaredReason = "missing_resource"
	// DeclaredSecret means that an object uses a secret, and the driver cannot
	// get its value.
	DeclaredSecret DeclaredReason = "secret"
	// DeclaredOtherWriters means that the options did not have OnlyWriter.
	DeclaredOtherWriters DeclaredReason = "other_writers"
)

// DeclaredBlocker prevents a plan. Message is for people. Partition and Resource
// have a value only for the reasons that refer to them.
type DeclaredBlocker struct {
	Reason    DeclaredReason  `json:"reason"`
	Message   string          `json:"message"`
	Partition string          `json:"partition"`
	Resource  *DeclaredMember `json:"resource"`
}

// DeclaredCheck is what prevents a plan on a device. Comparison is between the
// previous declaration and the current application. It is nil if there is no
// previous declaration or the application does not exist.
type DeclaredCheck struct {
	Device     DeviceIdentity      `json:"device"`
	Ready      bool                `json:"ready"`
	Blockers   []DeclaredBlocker   `json:"blockers"`
	Comparison *DeclaredComparison `json:"comparison"`
}

// AppliedDeclaration is a change that the device accepted. Comparison is between
// the desired declaration and the application after the request. It is nil after
// a deletion. The device accepts a property that it does not know, so look at
// Unconfirmed before you depend on a value.
type AppliedDeclaration struct {
	Device      DeviceIdentity      `json:"device"`
	Application ObjectPath          `json:"application"`
	Action      DeclaredAction      `json:"action"`
	Comparison  *DeclaredComparison `json:"comparison"`
}

// ComparedApplication is an application from a saved response, and its
// difference from a declaration.
type ComparedApplication struct {
	Application ObservedApplication `json:"application"`
	Comparison  DeclaredComparison  `json:"comparison"`
}

// DeclarationError is a declaration or a plan that is not valid. Reason is
// path, kind, response_kind, properties, name, read_only, partition, secret,
// duplicate, setting, no_declaration, applications, settings or no_resources.
// Fields has the values that the reason refers to, such as kind, name and
// property. It never has the value of a secret.
type DeclarationError struct {
	*APIError
	Reason string
	Fields map[string]string
}

// Unwrap returns the APIError.
func (err *DeclarationError) Unwrap() error { return err.APIError }

func invalidDeclaration(reason, field, value, message string) error {
	failure := &APIError{Code: "invalid_request", Message: fmt.Sprintf("%q %s", value, message)}
	return &DeclarationError{failure, reason, map[string]string{field: value}}
}

// DeclaredOutcome is what a failed change did to the application.
type DeclaredOutcome string

const (
	// DeclaredBlocked means that something prevented the plan, and no request
	// was sent.
	DeclaredBlocked DeclaredOutcome = "blocked"
	// DeclaredRefused means that the device refused the change, and a read shows
	// the same application.
	DeclaredRefused DeclaredOutcome = "refused"
	// DeclaredUncertain means that the application possibly changed. Read it
	// before you do anything else.
	DeclaredUncertain DeclaredOutcome = "uncertain"
	// DeclaredNotSent means that the connection or a read failed before the
	// change.
	DeclaredNotSent DeclaredOutcome = "not_sent"
)

// DeclaredApplyError is a change that did not run, or with a result that is not
// known.
type DeclaredApplyError struct {
	*APIError
	Outcome DeclaredOutcome
	// Delivery is how far the request came: NotSent, MaybeDelivered or Answered.
	Delivery string
	// Application is empty if Outcome is DeclaredNotSent.
	Application ObjectPath
	// Blockers has a value only for DeclaredBlocked.
	Blockers []DeclaredBlocker
	// Observed is the application after DeclaredUncertain. It is nil if the
	// application does not exist or the read failed.
	Observed *ObservedApplication
}

// Unwrap returns the APIError.
func (err *DeclaredApplyError) Unwrap() error { return err.APIError }

// declaredError adds the detail of a declared application to an error.
func declaredError(failure *APIError, detail json.RawMessage) error {
	if len(detail) == 0 {
		return failure
	}
	var change struct {
		Outcome     DeclaredOutcome      `json:"outcome"`
		Delivery    string               `json:"delivery"`
		Application ObjectPath           `json:"application"`
		Blockers    []DeclaredBlocker    `json:"blockers"`
		Observed    *ObservedApplication `json:"observed"`
	}
	if err := json.Unmarshal(detail, &change); err != nil {
		return err
	}
	if change.Outcome != "" {
		return &DeclaredApplyError{
			failure, change.Outcome, change.Delivery, change.Application, change.Blockers, change.Observed,
		}
	}
	var fields map[string]string
	if err := json.Unmarshal(detail, &fields); err != nil {
		return err
	}
	reason := fields["reason"]
	delete(fields, "reason")
	return &DeclarationError{failure, reason, fields}
}

type declaredInput struct {
	Driver   *ReadDriver  `json:"driver,omitempty"`
	Previous *Declaration `json:"previous"`
	Desired  *Declaration `json:"desired"`
}

// PlanDeclared plans a creation (previous is nil), a replacement, or a deletion
// (desired is nil). It does not connect to a device. previous must be the
// declaration that made the application. The two must have the same application
// and settings. If they do not make a plan, the error is a [DeclarationError].
func (client Client) PlanDeclared(ctx context.Context, previous, desired *Declaration) (DeclaredPlan, error) {
	var result struct {
		Application ObjectPath       `json:"application"`
		Action      DeclaredAction   `json:"action"`
		Changes     []DeclaredChange `json:"changes"`
	}
	input := declaredInput{Previous: previous, Desired: desired}
	if err := client.Invoke(ctx, "declared_plan", input, &result); err != nil {
		return DeclaredPlan{}, err
	}
	return DeclaredPlan{result.Application, result.Action, result.Changes, previous, desired}, nil
}

// CompareDeclared compares a declaration with the JSON body of a response that
// you saved. It does not connect to a device.
func (client Client) CompareDeclared(
	ctx context.Context, declaration Declaration, response json.RawMessage,
) (ComparedApplication, error) {
	var result ComparedApplication
	input := struct {
		Declaration Declaration     `json:"declaration"`
		Response    json.RawMessage `json:"response"`
	}{declaration, response}
	err := client.Invoke(ctx, "declared_compare", input, &result)
	return result, err
}

// DeclaredFault is what goes wrong in a rehearsal.
type DeclaredFault string

const (
	// DeclaredRefuse makes the device refuse the change.
	DeclaredRefuse DeclaredFault = "refuse"
	// DeclaredLoseResponse makes the change, and its response does not arrive.
	DeclaredLoseResponse DeclaredFault = "lose_response"
)

// DeclaredRehearsal is the device of a rehearsal. The zero value has the
// previous declaration of the plan, and makes no fault.
type DeclaredRehearsal struct {
	// Current is the application on the device, if it is not the previous one.
	Current *Declaration
	Fault   DeclaredFault
}

// RehearseDeclared runs a plan on a device in memory, with the requests and
// checks of a real one. It does not connect to a device. The device accepts
// every declaration, so this does not prove that a BIG-IP device does the same.
// The errors are the same as those of [Adaptor.ApplyDeclared].
func (client Client) RehearseDeclared(
	ctx context.Context, plan DeclaredPlan, rehearsal DeclaredRehearsal,
) (AppliedDeclaration, error) {
	var result AppliedDeclaration
	input := struct {
		declaredInput
		Current *Declaration  `json:"current"`
		Fault   DeclaredFault `json:"fault,omitempty"`
	}{declaredInput{Previous: plan.Previous, Desired: plan.Desired}, rehearsal.Current, rehearsal.Fault}
	err := client.Invoke(ctx, "declared_rehearse", input, &result)
	return result, err
}

// DeclaredApplications reads the path of each application of the Declarative
// API. The adaptor must use the native iControl REST driver. If the device
// changes during the read, the read fails.
func (adaptor Adaptor) DeclaredApplications(ctx context.Context) (DeclaredApplications, error) {
	var result DeclaredApplications
	input := struct {
		Driver ReadDriver `json:"driver"`
	}{adaptor.settings()}
	err := adaptor.invoke(ctx, "declared_applications", input, &result)
	return result, err
}

// DeclaredApplication reads an application as it is now.
func (adaptor Adaptor) DeclaredApplication(ctx context.Context, application ObjectPath) (DeclaredApplicationRead, error) {
	var result DeclaredApplicationRead
	input := struct {
		Driver      ReadDriver `json:"driver"`
		Application ObjectPath `json:"application"`
	}{adaptor.settings(), application}
	err := adaptor.invoke(ctx, "declared_application", input, &result)
	return result, err
}

// CheckDeclared finds what prevents a plan on this device. It changes nothing.
func (adaptor Adaptor) CheckDeclared(ctx context.Context, plan DeclaredPlan) (DeclaredCheck, error) {
	var result DeclaredCheck
	settings := adaptor.settings()
	input := declaredInput{&settings, plan.Previous, plan.Desired}
	err := adaptor.invoke(ctx, "declared_check", input, &result)
	return result, err
}

// DeclaredApplyOptions is the confirmation that a change needs.
type DeclaredApplyOptions struct {
	// OnlyWriter confirms that nothing else changes the application or its
	// objects until the call returns.
	OnlyWriter bool `json:"only_writer"`
}

// ApplyDeclared checks a plan, sends its request, and compares the result with
// the declaration.
//
// No device is qualified for a write yet. Thus a plan that needs a request
// always returns a [DeclaredApplyError] with the code deployment_blocked, and
// sends nothing.
func (adaptor Adaptor) ApplyDeclared(
	ctx context.Context, plan DeclaredPlan, options DeclaredApplyOptions,
) (AppliedDeclaration, error) {
	var result AppliedDeclaration
	settings := adaptor.settings()
	input := struct {
		declaredInput
		DeclaredApplyOptions
	}{declaredInput{&settings, plan.Previous, plan.Desired}, options}
	err := adaptor.invoke(ctx, "declared_apply", input, &result)
	return result, err
}
