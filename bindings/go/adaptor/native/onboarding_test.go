// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"fmt"
	"os"
	"slices"
	"strings"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func onboardingFixture(t *testing.T, name string) []byte {
	t.Helper()
	text, err := os.ReadFile("../../../../fixtures/onboarding/" + name)
	if err != nil {
		t.Fatal(err)
	}
	return text
}

func TestTheReadsOfDeclarativeOnboarding(t *testing.T) {
	ctx, device := context.Background(), deviceOfReplies(t, onboardingFixture(t, "replies.tsv"))
	document := onboardingFixture(t, "document.json")

	extension, err := device.OnboardingExtension(ctx)
	if err != nil || extension != (native.OnboardingExtension{Version: "1.49.0", SchemaCurrent: "1.49.0", SchemaMinimum: "1.0.0"}) {
		t.Fatalf("extension: %+v, %v", extension, err)
	}

	preview, err := device.OnboardingPreview(ctx, document)
	if err != nil {
		t.Fatal(err)
	}
	if preview.Previous.State != "empty" || preview.PossibleRestores == nil || len(preview.PossibleRestores) != 0 ||
		preview.Observed.State != "inspected" || !slices.Equal(preview.KnownClasses, []string{"License", "VLAN"}) {
		t.Errorf("preview: %+v", preview)
	}
	vlan := slices.IndexFunc(preview.Requested, func(entry native.OnboardingEntry) bool { return entry.Class == "VLAN" })
	if vlan < 0 || preview.Requested[vlan].Name != "internal" || !slices.Equal(preview.Requested[vlan].Properties, []string{"mtu", "tag"}) {
		t.Errorf("requested: %+v", preview.Requested)
	}
	if !slices.ContainsFunc(preview.SideEffects, func(effect native.OnboardingSideEffect) bool {
		return effect.Kind == native.OnboardingRemove && effect.Class == "VLAN" && strings.Contains(effect.Name, "spare") &&
			strings.Contains(fmt.Sprint(effect), "spare")
	}) {
		t.Errorf("side effects: %+v", preview.SideEffects)
	}

	changes, err := device.OnboardingChanges(ctx, document)
	if err != nil {
		t.Fatal(err)
	}
	mtu := slices.IndexFunc(changes.Fields, func(change native.OnboardingFieldChange) bool { return change.Field == "mtu" })
	if mtu < 0 {
		t.Fatalf("changes: %+v", changes)
	}
	change := changes.Fields[mtu]
	if *change.Key != (native.Key{Kind: "net/vlan", Name: "/Common/internal"}) || change.Effect != native.OnboardingChange ||
		!change.Now.Value.Equal(native.Integer(1500)) || !change.After.Value.Equal(native.Integer(9000)) ||
		!slices.Equal(change.Paths, []string{"/Common/internal/mtu"}) {
		t.Errorf("mtu: %+v", change)
	}
	if !slices.ContainsFunc(changes.Unmapped, func(one native.OnboardingUnmapped) bool { return one.Class == "License" }) ||
		strings.Contains(fmt.Sprintf("%+v %+v", preview, changes), "fixture-document-value") {
		t.Errorf("unmapped: %+v", changes.Unmapped)
	}

	task, err := device.OnboardingTask(ctx, "d7b29a78-374f-4d15-ae25-90e23bfc312c")
	if err != nil || task.State != native.OnboardingSucceeded || *task.ResultCode != 200 || task.RolledBack || task.MessageID != "" {
		t.Errorf("task: %+v, %v", task, err)
	}
	if _, err := device.OnboardingTask(ctx, "../info"); err == nil {
		t.Error("a wrong task ID was accepted")
	}
	if _, err := device.OnboardingPreview(ctx, []byte(`{"password": fixture-secret}`)); err == nil || strings.Contains(err.Error(), "fixture-secret") {
		t.Errorf("a wrong document: %v", err)
	}
}
