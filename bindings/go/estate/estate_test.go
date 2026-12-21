// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package estate_test

import (
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func TestEstateRehearsalAndReadOnlyDrivers(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to replay fixtures")
	}
	root, err := filepath.Abs(filepath.Join("..", "..", "..", "fixtures", "estate"))
	if err != nil {
		t.Fatal(err)
	}
	fixture, err := os.ReadFile(filepath.Join(root, "checkout-rehearsal.json"))
	if err != nil {
		t.Fatal(err)
	}
	var input estate.RehearsalInput
	if err := json.Unmarshal(fixture, &input); err != nil {
		t.Fatal(err)
	}
	client := bigip.Client{Executable: bridge}
	ctx := context.Background()
	success, err := estate.RehearseEstate(ctx, client, input)
	if err != nil || success.Mode != estate.TransactionComplete || len(success.Writes) != 6 ||
		success.Writes[5].Object.Kind != "gtm/wideip/a" {
		t.Fatalf("apply = %+v, %v", success, err)
	}

	check, err := estate.CheckDeployment(ctx, client, estate.FixtureBackend(input))
	if err != nil || !check.Ready || len(check.Blockers) != 0 {
		t.Fatalf("check = %+v, %v", check, err)
	}
	input.Reject = &input.Manifest.Publication
	rollback, err := estate.RehearseEstate(ctx, client, input)
	if err != nil || rollback.Mode != estate.TransactionRolledBack || rollback.Failure == nil ||
		len(rollback.Pending) != 0 || len(rollback.Writes) != 11 {
		t.Fatalf("rollback = %+v, %v", rollback, err)
	}
	deploy, err := estate.Deploy(ctx, client, estate.FixtureBackend(input))
	if err != nil || deploy.Mode != estate.TransactionRolledBack || len(deploy.Pending) != 0 ||
		len(deploy.Writes) != len(rollback.Writes) {
		t.Fatalf("deploy = %+v, %v", deploy, err)
	}
	if rollback.Writes[5].Applied || rollback.Writes[5].Restoring {
		t.Fatalf("expected rejected publication, got %+v", rollback.Writes[5])
	}
	for i, write := range rollback.Writes[6:] {
		if !write.Restoring || write.Object != rollback.Writes[4-i].Object {
			t.Fatalf("invalid compensation order: %+v", rollback.Writes)
		}
	}
	for _, object := range rollback.Observed {
		if object.Observation.State != model.VersionedAbsent {
			t.Fatalf("rollback left %+v", object)
		}
	}

	input.Reject = nil
	input.RollbackAfterApply = true
	input.BlockDrain = true
	draining, err := estate.RehearseEstate(ctx, client, input)
	if err != nil || draining.Mode != estate.TransactionRollback || len(draining.Pending) != 6 ||
		len(draining.Writes) != 7 || !draining.Writes[6].Restoring ||
		draining.Writes[6].Object.Kind != "gtm/wideip/a" {
		t.Fatalf("drain barrier = %+v, %v", draining, err)
	}

	driver := transport.ReadDriver{Kind: transport.ArchiveDriver, Format: "scf", Path: filepath.Join(root, "checkout.scf")}
	result, err := adaptor.Observe(ctx, client, adaptor.ObserveInput{Driver: driver, ID: input.Manifest.Sites[0].Listener, Fields: []string{"pool"}})
	if err != nil || result.Observation.State != model.Present || string(result.Observation.Value) != `{"pool":"/Common/checkout-backend"}` {
		t.Fatalf("observation = %+v, %v", result, err)
	}
	preview, err := estate.PreviewEstateWithDrivers(ctx, client, estate.ConnectedEstateInput{
		Manifest: input.Manifest,
		Drivers:  map[string]transport.ReadDriver{"east": driver},
	})
	if err != nil || len(preview.Steps) != 6 || len(preview.Diagnostics) != 3 ||
		preview.Steps[5].Action != estate.Blocked {
		t.Fatalf("connected preview = %+v, %v", preview, err)
	}
	for _, diagnostic := range preview.Diagnostics {
		if diagnostic.Code != "bigip.read.failed" || diagnostic.Class == nil || *diagnostic.Class != "unsupported" ||
			diagnostic.Delivery == nil || *diagnostic.Delivery != "not-sent" {
			t.Fatalf("read diagnostic = %+v", diagnostic)
		}
	}
}

func TestTypedOperationsWithBridge(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to replay fixtures")
	}
	read := func(path string) []byte {
		t.Helper()
		data, err := os.ReadFile(filepath.Join("..", "..", "..", path))
		if err != nil {
			t.Fatal(err)
		}
		return data
	}
	client := bigip.Client{Executable: bridge}
	ctx := context.Background()

	var input estate.EstateInput
	if err := json.Unmarshal(read("fixtures/estate/checkout-estate.json"), &input); err != nil {
		t.Fatal(err)
	}
	steps, err := estate.PreviewEstate(ctx, client, input)
	if err != nil || len(steps) == 0 || steps[len(steps)-1].ID.Kind != "gtm/wideip/a" ||
		steps[len(steps)-1].ID.Path().Partition() != "Common" {
		t.Fatalf("estate preview = %+v, %v", steps, err)
	}
}
