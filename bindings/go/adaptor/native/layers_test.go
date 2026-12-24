// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bytes"
	"context"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

func TestBaselineDraftsKeepTheModuleAndOnlyTheReviewedDOScope(t *testing.T) {
	_, device := openFixture(t, fixture(t))
	_, err := device.Provisioning("ltm", "invalid", "")
	expectCode(t, err, "bigip.c.argument")
	provisioning, err := device.Provisioning("ltm", "minimum", "provision")
	if err != nil {
		t.Fatal(err)
	}
	defer provisioning.Close()
	stored, err := provisioning.Stored()
	if err != nil || provisioning.RequestID() != "provision" ||
		!bytes.Contains(stored, []byte("minimum")) || !bytes.Contains(stored, []byte(`"kind":"sys/provision","name":"ltm"`)) {
		t.Fatalf("provisioning draft: %s, %v", stored, err)
	}

	reviewed := []byte(`{
	  "class":"Device","schemaVersion":"1.9.0","async":true,
	  "Common":{"class":"Tenant","license":{"class":"License","regKey":"fixture-private-value"}}
	}`)
	onboarding, err := device.Onboarding(reviewed, secret.SecretToken{Secret: "device-doc", Version: "v1"}, "onboard")
	if err != nil {
		t.Fatal(err)
	}
	defer onboarding.Close()
	stored, err = onboarding.Stored()
	if err != nil || onboarding.RequestID() != "onboard" ||
		!bytes.Contains(stored, []byte("License")) || !bytes.Contains(stored, []byte("device-doc")) ||
		bytes.Contains(stored, []byte("fixture-private-value")) {
		t.Fatalf("onboarding draft: %s, %v", stored, err)
	}
	if failed, err := device.Onboarding(reviewed, secret.SecretToken{Secret: "device-doc"}, ""); err == nil {
		failed.Close()
		t.Fatal("accepted an unversioned DO document")
	}
}

func TestWorkloadDraftChecksPlacementAndCommitsThroughTheDevice(t *testing.T) {
	ctx := context.Background()
	_, device := openFixture(t, fixture(t))
	document := []byte(`
version: 1
application: checkout
owner: payments
components:
  backend:
    kind: ltm/pool
    role: edge
    name: /P/backend
    spec:
      load-balancing-mode: ratio-member
  shared:
    kind: ltm/pool
    name: /P/checkout
    management: borrowed
`)
	_, err := device.Workload(document, map[string]string{"edge": "other"}, "")
	expectCode(t, err, "bigip.preview.path")
	workload, err := device.Workload(document, map[string]string{"edge": "east-a"}, "checkout-v1")
	if err != nil {
		t.Fatal(err)
	}
	defer workload.Close()
	if err := workload.Load(ctx); err != nil {
		t.Fatal(err)
	}
	preview, err := workload.Preview()
	if err != nil {
		t.Fatal(err)
	}
	backend := key(t, device, "ltm/pool", "/P/backend")
	changes := preview.Changes()
	if !preview.Ready() || len(changes) != 1 || changes[0].Key != backend {
		t.Fatalf("unexpected workload preview: %s", preview.JSON())
	}
	outcome, err := workload.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() {
		t.Fatal("the checked workload did not commit")
	}
	view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{backend}})
	if err != nil {
		t.Fatal(err)
	}
	if _, exists := view.Get(backend); !exists {
		t.Fatal("native readback did not find the workload pool")
	}
}
