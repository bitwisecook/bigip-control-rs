// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"errors"
	"maps"
	"os"
	"slices"
	"testing"
)

func declaredShop(description string) *Declaration {
	return &Declaration{Application: "/Common/shop", Resources: []DeclaredResource{
		{Kind: "tm:ltm:pool", Properties: map[string]any{"name": "web", "description": description}},
	}}
}

func TestDeclarationRefusesABadPathOrSetting(t *testing.T) {
	for _, path := range []ObjectPath{"", "shop", "/shop", "/Common/app/shop"} {
		if _, err := json.Marshal(Declaration{Application: path}); err == nil {
			t.Errorf("accepted the application path %q", path)
		}
	}
	setting := declaredShop("after")
	setting.Settings = map[string]any{"partition": "Other"}
	resource := DeclaredResource{Kind: "tm:ltm:rule", Properties: map[string]any{"name": "web"},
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
	data, err := json.Marshal(Declaration{Application: "/Common/shop", Settings: map[string]any{"example": true}})
	if err != nil || string(data) != `{"example":true,"name":"shop","partition":"Common","resources":[]}` {
		t.Fatalf("unexpected declaration %s, %v", data, err)
	}
}

func TestDeclaredCheckHasTypedBlockers(t *testing.T) {
	var check DeclaredCheck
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
	if !(DeclaredComparison{}).Confirmed() {
		t.Error("an empty comparison is confirmed")
	}
}

func TestPlanDeclaredWithBridge(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to plan applications")
	}
	client, ctx := Client{Executable: bridge}, context.Background()
	for _, test := range []struct {
		previous, desired *Declaration
		action            DeclaredAction
		change            DeclaredResourceAction
		properties        []string
	}{
		{nil, declaredShop("after"), DeclaredCreate, DeclaredAdd, nil},
		{declaredShop("before"), declaredShop("after"), DeclaredReplace, DeclaredUpdate, []string{"description"}},
		{declaredShop("after"), nil, DeclaredDelete, DeclaredRemove, nil},
		{declaredShop("after"), declaredShop("after"), DeclaredUnchanged, DeclaredKeep, nil},
	} {
		plan, err := client.PlanDeclared(ctx, test.previous, test.desired)
		if err != nil {
			t.Fatal(err)
		}
		if plan.Application != "/Common/shop" || plan.Action != test.action || len(plan.Changes) != 1 ||
			plan.Changes[0].Action != test.change || !slices.Equal(plan.Changes[0].Properties, test.properties) {
			t.Errorf("unexpected plan %+v", plan)
		}
	}
	_, err := client.PlanDeclared(ctx, nil, nil)
	var rejected *APIError
	if !errors.As(err, &rejected) || rejected.Code != "invalid_request" {
		t.Errorf("unexpected error %v", err)
	}
	for _, test := range []struct {
		desired *Declaration
		reason  string
		fields  map[string]string
	}{
		{nil, "no_declaration", map[string]string{}},
		{&Declaration{Application: "/Common/shop"}, "no_resources", map[string]string{"application": "/Common/shop"}},
		{&Declaration{Application: "shop"}, "path", map[string]string{"path": "shop"}},
		{&Declaration{Application: "/Common/shop", Resources: []DeclaredResource{{Kind: "pool"}}}, "kind",
			map[string]string{"kind": "pool"}},
		{&Declaration{Application: "/Common/shop", Resources: []DeclaredResource{
			{Kind: "tm:ltm:pool", Properties: map[string]any{"name": "web", "generation": 1}},
		}}, "read_only", map[string]string{"kind": "tm:ltm:pool", "name": "web", "property": "generation"}},
	} {
		_, err := client.PlanDeclared(ctx, nil, test.desired)
		var invalid *DeclarationError
		if !errors.As(err, &invalid) || invalid.Reason != test.reason || !maps.Equal(invalid.Fields, test.fields) ||
			!errors.As(err, &rejected) || rejected.Code != "invalid_request" {
			t.Errorf("unexpected error %#v for %s", err, test.reason)
		}
	}
}

func TestRehearseAndCompareWithBridge(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to rehearse changes")
	}
	client, ctx := Client{Executable: bridge}, context.Background()
	plan, err := client.PlanDeclared(ctx, declaredShop("before"), declaredShop("after"))
	if err != nil {
		t.Fatal(err)
	}
	applied, err := client.RehearseDeclared(ctx, plan, DeclaredRehearsal{})
	if err != nil || applied.Action != DeclaredReplace || !applied.Comparison.Confirmed() {
		t.Errorf("unexpected result %+v, %v", applied, err)
	}
	other := &Declaration{Application: "/Common/other"}
	for _, test := range []struct {
		rehearsal DeclaredRehearsal
		outcome   DeclaredOutcome
		delivery  string
		blockers  int
		observed  bool
	}{
		{DeclaredRehearsal{Current: other}, DeclaredBlocked, "NotSent", 1, false},
		{DeclaredRehearsal{Fault: DeclaredRefuse}, DeclaredRefused, "Answered", 0, false},
		{DeclaredRehearsal{Fault: DeclaredLoseResponse}, DeclaredUncertain, "MaybeDelivered", 0, true},
	} {
		_, err := client.RehearseDeclared(ctx, plan, test.rehearsal)
		var failed *DeclaredApplyError
		if !errors.As(err, &failed) || failed.Outcome != test.outcome || failed.Delivery != test.delivery ||
			failed.Application != "/Common/shop" || len(failed.Blockers) != test.blockers ||
			(failed.Observed != nil) != test.observed {
			t.Errorf("unexpected failure %#v", err)
		}
	}
	response := json.RawMessage(`{"name":"/Common/shop","partition":"Common","resources":[
		{"kind":"tm:ltm:pool","properties":{"fullPath":"/Common/shop/web","description":"other"}}]}`)
	found, err := client.CompareDeclared(ctx, *declaredShop("after"), response)
	if err != nil || found.Application.Resources[0].Path != "/Common/shop/web" ||
		found.Comparison.Unconfirmed[0].Doubt != DeclaredDifferent {
		t.Errorf("unexpected comparison %+v, %v", found, err)
	}
}
