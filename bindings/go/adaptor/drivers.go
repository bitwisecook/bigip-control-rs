// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package adaptor

import (
	"context"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/declared"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/tmsh"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// Tmsh reads any component of tmsh: its configuration, its state or its manual
// page. The driver can use SSH, iControl REST or your transport, but not an
// archive. See [tmsh.Read].
func (adaptor Adaptor) Tmsh(ctx context.Context, query tmsh.TmshQuery) (tmsh.TmshOutput, error) {
	return tmsh.Read(ctx, adaptor.client, adaptor.connected(), query)
}

// TmshWriter returns a writer for the device of the adaptor. It does not open a
// connection.
func (adaptor Adaptor) TmshWriter() tmsh.TmshWriter {
	return tmsh.NewTmshWriter(adaptor.client, adaptor.full())
}

// Route returns a route. The parameters replace the template segments, in
// order. The adaptor must use the native REST driver.
func (adaptor Adaptor) Route(template string, parameters ...string) (rest.Route, error) {
	return rest.NewRoute(adaptor.client, adaptor.connected(), template, parameters...)
}

type declaredInput struct {
	Driver   *transport.ReadDriver `json:"driver,omitempty"`
	Previous *declared.Declaration `json:"previous"`
	Desired  *declared.Declaration `json:"desired"`
}

// DeclaredApplications reads the path of each application of the Declarative
// API. The adaptor must use the native iControl REST driver. If the device
// changes during the read, the read fails.
func (adaptor Adaptor) DeclaredApplications(ctx context.Context) (declared.DeclaredApplications, error) {
	var result declared.DeclaredApplications
	input := struct {
		Driver transport.ReadDriver `json:"driver"`
	}{adaptor.settings()}
	err := adaptor.invoke(ctx, "declared_applications", input, &result)
	return result, err
}

// DeclaredApplication reads an application as it is now.
func (adaptor Adaptor) DeclaredApplication(ctx context.Context, application model.ObjectPath) (declared.DeclaredApplicationRead, error) {
	var result declared.DeclaredApplicationRead
	input := struct {
		Driver      transport.ReadDriver `json:"driver"`
		Application model.ObjectPath     `json:"application"`
	}{adaptor.settings(), application}
	err := adaptor.invoke(ctx, "declared_application", input, &result)
	return result, err
}

// CheckDeclared finds what prevents a plan on this device. It changes nothing.
func (adaptor Adaptor) CheckDeclared(ctx context.Context, plan declared.DeclaredPlan) (declared.DeclaredCheck, error) {
	var result declared.DeclaredCheck
	settings := adaptor.settings()
	input := declaredInput{&settings, plan.Previous, plan.Desired}
	err := adaptor.invoke(ctx, "declared_check", input, &result)
	return result, err
}

// ApplyDeclared checks a plan, sends its request, and compares the result with
// the declaration.
//
// No device is qualified for a write yet. Thus a plan that needs a request
// always returns a [declared.DeclaredApplyError] with the code
// deployment_blocked, and sends nothing.
func (adaptor Adaptor) ApplyDeclared(
	ctx context.Context, plan declared.DeclaredPlan, options declared.DeclaredApplyOptions,
) (declared.AppliedDeclaration, error) {
	var result declared.AppliedDeclaration
	settings := adaptor.settings()
	input := struct {
		declaredInput
		declared.DeclaredApplyOptions
	}{declaredInput{&settings, plan.Previous, plan.Desired}, options}
	err := adaptor.invoke(ctx, "declared_apply", input, &result)
	return result, err
}
