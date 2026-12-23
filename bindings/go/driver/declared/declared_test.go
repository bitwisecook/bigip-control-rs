// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package declared_test

import (
	"context"
	"encoding/json"
	"errors"
	"maps"
	"os"
	"slices"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/declared"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func declaredShop(description string) *declared.Declaration {
	return &declared.Declaration{Application: "/Common/shop", Resources: []declared.DeclaredResource{
		{Kind: "tm:ltm:pool", Properties: map[string]any{"name": "web", "description": description}},
	}}
}

func TestDeclarationRefusesABadPathOrSetting(t *testing.T) {
	for _, path := range []model.ObjectPath{"", "shop", "/shop", "/Common/app/shop"} {
		if _, err := json.Marshal(declared.Declaration{Application: path}); err == nil {
			t.Errorf("accepted the application path %q", path)
		}
	}
	setting := declaredShop("after")
	setting.Settings = map[string]any{"partition": "Other"}
	resource := declared.DeclaredResource{Kind: "tm:ltm:rule", Properties: map[string]any{"name": "web"},
		Settings: map[string]any{"fromData": map[string]any{"text": "a"}}}
	message, err := json.Marshal(resource)
	if want := `{"fromData":{"text":"a"},"kind":"tm:ltm:rule","properties":{"name":"web"}}`; err != nil || string(message) != want {
		t.Errorf("unexpected object %s, %v", message, err)
	}
	resource.Settings = map[string]any{"kind": "other"}
	if _, err := json.Marshal(resource); err == nil {
		t.Error("accepted a setting that replaces the kind")
	}
	if _, err := json.Marshal(setting); err == nil {
		t.Error("accepted a setting that replaces the partition")
	}
	data, err := json.Marshal(declared.Declaration{Application: "/Common/shop", Settings: map[string]any{"example": true}})
	if err != nil || string(data) != `{"example":true,"name":"shop","partition":"Common","resources":[]}` {
		t.Fatalf("unexpected declaration %s, %v", data, err)
	}
}

func TestDeclaredCheckHasTypedBlockers(t *testing.T) {
	var check declared.DeclaredCheck
	data := `{"ready":false,"blockers":[
		{"reason":"missing_partition","partition":"Store","message":"no Store"},
		{"reason":"missing_resource","resource":{"kind":"tm:ltm:pool","name":"web"},"message":"no web"}],
		"comparison":{"incomplete":true,"missing":[],"unexpected":[],"unconfirmed":[
		{"kind":"tm:ltm:pool","name":"web","property":"monitor","doubt":"not_reported"}]}}`
	if err := json.Unmarshal([]byte(data), &check); err != nil {
		t.Fatal(err)
	}
	if check.Blockers[0].Partition != "Store" || check.Blockers[1].Resource.Name != "web" ||
		check.Comparison.Unconfirmed[0].Name != "web" || check.Comparison.Confirmed() || !check.Comparison.Incomplete {
		t.Fatalf("unexpected check %+v", check)
	}
	if !(declared.DeclaredComparison{}).Confirmed() {
		t.Error("an empty comparison is confirmed")
	}
}

func TestPlanDeclaredWithBridge(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to plan applications")
	}
	client, ctx := bigip.Client{Executable: bridge}, context.Background()
	for _, test := range []struct {
		previous, desired *declared.Declaration
		action            declared.DeclaredAction
		change            declared.DeclaredResourceAction
		properties        []string
	}{
		{nil, declaredShop("after"), declared.DeclaredCreate, declared.DeclaredAdd, nil},
		{declaredShop("before"), declaredShop("after"), declared.DeclaredReplace, declared.DeclaredUpdate, []string{"description"}},
		{declaredShop("after"), nil, declared.DeclaredDelete, declared.DeclaredRemove, nil},
		{declaredShop("after"), declaredShop("after"), declared.DeclaredUnchanged, declared.DeclaredKeep, nil},
	} {
		plan, err := declared.PlanDeclared(ctx, client, test.previous, test.desired)
		if err != nil {
			t.Fatal(err)
		}
		if plan.Application != "/Common/shop" || plan.Action != test.action || len(plan.Changes) != 1 ||
			plan.Changes[0].Action != test.change || !slices.Equal(plan.Changes[0].Properties, test.properties) {
			t.Errorf("unexpected plan %+v", plan)
		}
	}
	_, err := declared.PlanDeclared(ctx, client, nil, nil)
	var rejected *bigip.APIError
	if !errors.As(err, &rejected) || rejected.Code != "bigip.protocol.invalid-request" {
		t.Errorf("unexpected error %v", err)
	}
	for _, test := range []struct {
		desired *declared.Declaration
		reason  string
		fields  map[string]string
	}{
		{nil, "no_declaration", map[string]string{}},
		{&declared.Declaration{Application: "/Common/shop"}, "no_resources", map[string]string{"application": "/Common/shop"}},
		{&declared.Declaration{Application: "shop"}, "path", map[string]string{"path": "shop"}},
		{&declared.Declaration{Application: "/Common/shop", Resources: []declared.DeclaredResource{{Kind: "pool"}}}, "kind",
			map[string]string{"kind": "pool"}},
		{&declared.Declaration{Application: "/Common/shop", Resources: []declared.DeclaredResource{
			{Kind: "tm:ltm:pool", Properties: map[string]any{"name": "web", "generation": 1}},
		}}, "read_only", map[string]string{"kind": "tm:ltm:pool", "name": "web", "property": "generation"}},
	} {
		_, err := declared.PlanDeclared(ctx, client, nil, test.desired)
		var invalid *declared.DeclarationError
		if !errors.As(err, &invalid) || invalid.Reason != test.reason || !maps.Equal(invalid.Fields, test.fields) ||
			!errors.As(err, &rejected) || rejected.Code != "bigip.protocol.invalid-request" {
			t.Errorf("unexpected error %#v for %s", err, test.reason)
		}
	}
}

func TestRehearseAndCompareWithBridge(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to rehearse changes")
	}
	client, ctx := bigip.Client{Executable: bridge}, context.Background()
	plan, err := declared.PlanDeclared(ctx, client, declaredShop("before"), declaredShop("after"))
	if err != nil {
		t.Fatal(err)
	}
	applied, err := declared.RehearseDeclared(ctx, client, plan, declared.DeclaredRehearsal{})
	if err != nil || applied.Action != declared.DeclaredReplace || !applied.Comparison.Confirmed() {
		t.Errorf("unexpected result %+v, %v", applied, err)
	}
	other := &declared.Declaration{Application: "/Common/other"}
	for _, test := range []struct {
		rehearsal declared.DeclaredRehearsal
		outcome   declared.DeclaredOutcome
		delivery  string
		blockers  int
		observed  bool
	}{
		{declared.DeclaredRehearsal{Current: other}, declared.DeclaredBlocked, "not-sent", 1, false},
		{declared.DeclaredRehearsal{Fault: declared.DeclaredRefuse}, declared.DeclaredRefused, "answered", 0, false},
		{declared.DeclaredRehearsal{Fault: declared.DeclaredLoseResponse}, declared.DeclaredUncertain, "maybe-delivered", 0, true},
	} {
		_, err := declared.RehearseDeclared(ctx, client, plan, test.rehearsal)
		var failed *declared.DeclaredApplyError
		if !errors.As(err, &failed) || failed.Outcome != test.outcome || failed.Delivery != test.delivery ||
			failed.Application != "/Common/shop" || len(failed.Blockers) != test.blockers ||
			(failed.Observed != nil) != test.observed {
			t.Errorf("unexpected failure %#v", err)
		}
	}
	response := json.RawMessage(`{"name":"/Common/shop","partition":"Common","resources":[
		{"kind":"tm:ltm:pool","properties":{"fullPath":"/Common/shop/web","description":"other"}}]}`)
	found, err := declared.CompareDeclared(ctx, client, *declaredShop("after"), response)
	if err != nil || found.Application.Resources[0].Path != "/Common/shop/web" ||
		found.Comparison.Unconfirmed[0].Doubt != declared.DeclaredDifferent {
		t.Errorf("unexpected comparison %+v, %v", found, err)
	}
}
