// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package adaptor

import (
	"context"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/declared"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/tmsh"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// TmshWriter returns a writer for the device of the adaptor. It does not open a
// connection.
func (adaptor Adaptor) TmshWriter() tmsh.TmshWriter {
	return tmsh.NewTmshWriter(adaptor.client, adaptor.full())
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
