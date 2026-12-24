// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package model_test

import (
	"context"
	"encoding/json"
	"errors"
	"net/netip"
	"os"
	"path/filepath"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

const checkoutConfiguration = "../../../fixtures/objects/checkout.conf"

func loadCheckout(t *testing.T, whole bool) *model.View {
	t.Helper()
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to load views")
	}
	path, err := filepath.Abs(checkoutConfiguration)
	if err != nil {
		t.Fatal(err)
	}
	file := must[*native.Connection](t)(native.File(path))
	defer file.Close()
	ctx, drivers := context.Background(), native.Drivers{"east": {native.ArchiveDriver{Connection: file}}}
	adaptor := must[*native.Adaptor](t)(native.Open(ctx, drivers, native.Providers{}))
	defer adaptor.Close()
	device := must[*native.Device](t)(adaptor.Device("east"))
	defer device.Close()
	loaded := must[*native.View](t)(device.Load(ctx, native.LoadOptions{
		Kinds: []string{"ltm/virtual"}, Follow: []string{"default-pool.members"}, Whole: whole,
	}))
	defer loaded.Close()
	return must[*model.View](t)(loaded.Model(bigip.Client{Executable: bridge}))
}

func must[T any](t *testing.T) func(T, error) T {
	return func(value T, err error) T {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		return value
	}
}

func TestAddressesKeepEveryPart(t *testing.T) {
	for text, plain := range map[string]string{
		"10.0.0.1%5:443": "10.0.0.1", "10.0.0.1:0": "10.0.0.1", "2001:db8::1%5.443": "2001:db8::1",
	} {
		destination := must[model.Destination](t)(model.ParseDestination(text))
		if destination.String() != text || destination.Addr() != netip.MustParseAddr(plain) {
			t.Fatalf("%s became %s", text, destination)
		}
		stored := must[[]byte](t)(json.Marshal(map[model.Destination]model.Destination{destination: destination}))
		var back map[model.Destination]model.Destination
		if err := json.Unmarshal(stored, &back); err != nil || back[destination] != destination {
			t.Fatalf("%s became %v: %v", text, back, err)
		}
		binary := must[[]byte](t)(destination.Address().MarshalBinary())
		var address model.Address
		if err := address.UnmarshalBinary(binary); err != nil || address != destination.Address() {
			t.Fatalf("%s became %s: %v", destination.Address(), address, err)
		}
	}
	web := model.NewDestination(netip.MustParseAddr("10.0.0.1"), 443)
	if web == web.In(0) || web.In(0) == web.In(5) || web.In(0).Compare(web.In(5)) >= 0 {
		t.Fatal("a route domain must count")
	}
	if !web.Address().Less(web.In(0).Address()) {
		t.Fatal("an address with no route domain sorts first")
	}
	if !netip.MustParsePrefix("10.0.0.0/8").Contains(web.In(5).Addr()) {
		t.Fatal("a network ignores the route domain")
	}
	for _, wrong := range []string{"", "10.0.0.1", "10.0.0.1:65536", "10.0.0.1%x:1", "web:80", "2001:db8::1:443"} {
		if found, err := model.ParseDestination(wrong); err == nil {
			t.Fatalf("%q became %s", wrong, found)
		}
	}
}

func TestZeroObjectsAreHarmless(t *testing.T) {
	var server model.LtmVirtual
	if server.Name() != "" || server.Destination().IsValid() || server.Err() != nil || server.UsedBy() != nil {
		t.Fatal("a zero object has nothing")
	}
	if _, err := server.DefaultPool(); !errors.Is(err, model.ErrNotConfigured) {
		t.Fatal(err)
	}
}

func TestLinksLeadToObjects(t *testing.T) {
	view := loadCheckout(t, true)
	server := must[model.LtmVirtual](t)(view.LtmVirtual("/Shop/checkout"))
	pool := must[model.LtmPool](t)(server.DefaultPool())
	member := must[model.LtmPoolMember](t)(pool.Member("/Common/web1:8443"))
	if member.Destination() != model.NewDestination(netip.MustParseAddr("10.3.29.10"), 8443) || member.Ratio() != 2 {
		t.Fatalf("%s has %s and ratio %d", member, member.Destination(), member.Ratio())
	}
	if node := must[model.LtmNode](t)(member.Node()); node.Address().Addr != member.Destination().Addr() {
		t.Fatal(node.Address())
	}
	if parent, ok := member.Parent(); !ok || parent != model.Object(pool) {
		t.Fatal("a member belongs to its pool")
	}
	if server.Destination().String() != "10.2.0.10%5:443" || !server.Enabled() || server.IsSet("description") {
		t.Fatal(server.Destination())
	}
	if err := errors.Join(server.Err(), pool.Err(), member.Err()); err != nil {
		t.Fatal(err)
	}

	broken := must[model.LtmVirtual](t)(view.LtmVirtual("/Shop/checkout_v6"))
	_, err := broken.DefaultPool()
	if !errors.Is(err, model.ErrNotFound) || err.Error() != "ltm virtual /Shop/checkout_v6 default-pool -> /Shop/gone: not found" {
		t.Fatal(err)
	}
	if _, err := pool.Monitors(); !errors.Is(err, model.ErrNotLoaded) {
		t.Fatal(err)
	}
	if _, err := view.LtmPool("/Shop/nowhere"); !errors.Is(err, model.ErrNotFound) {
		t.Fatal(err)
	}
	if _, err := loadCheckout(t, false).LtmPool("/Shop/nowhere"); !errors.Is(err, model.ErrNotLoaded) {
		t.Fatal(err)
	}
}

func TestObjectsSayWhatUsesThem(t *testing.T) {
	view := loadCheckout(t, true)
	seen := map[model.Object]int{}
	for _, server := range view.LtmVirtuals() {
		if pool, err := server.DefaultPool(); err == nil {
			seen[pool]++
		}
	}
	blue := must[model.LtmPool](t)(view.LtmPool("/Shop/blue"))
	if seen[blue] != 1 || len(seen) != 1 {
		t.Fatal(seen)
	}
	for _, use := range must[model.LtmPool](t)(view.LtmPool("/Shop/green")).UsedBy() {
		switch user := use.Object.(type) {
		case model.LtmRule:
			if user.Name() != "/Shop/route" || !use.InCode || use.Field != "pool" {
				t.Fatal(use)
			}
		default:
			t.Fatalf("unexpected user %s", user)
		}
	}
	policy := must[model.Object](t)(view.Get(model.ObjectRef{Kind: "ltm policy", Name: "/Shop/paths"}))
	if _, ok := policy.(model.GenericObject); !ok || policy.Kind() != "ltm policy" {
		t.Fatalf("%T %s", policy, policy)
	}
	other := loadCheckout(t, true)
	same := must[model.Object](t)(other.Get(blue.Ref()))
	if same == model.Object(blue) || same.Ref() != blue.Ref() {
		t.Fatal("an object belongs to its own view")
	}
}

func TestDraftsChangeNothingElse(t *testing.T) {
	ctx := context.Background()
	view := loadCheckout(t, true)
	server := must[model.LtmVirtual](t)(view.LtmVirtual("/Shop/checkout"))
	blue := must[model.LtmPool](t)(server.DefaultPool())
	node := must[model.LtmNode](t)(view.LtmNode("/Common/web1"))

	draft := view.Draft()
	draft.Rename(blue, "/Shop/old")
	draft.Rename(node, "/Common/web9")
	canary := draft.AddLtmPool("/Shop/canary")
	canary.AddMember(node, 9443).SetRatio(3)
	spare := draft.AddLtmNode("/Common/spare", model.NewAddress(netip.MustParseAddr("10.3.29.12")))
	canary.AddMember(spare.Node(), 9443)
	server.Edit(draft).SetDescription("").SetEnabled(false).
		SetDestination(model.NewDestination(netip.MustParseAddr("10.2.0.11"), 443).In(5))
	must[model.LtmVirtual](t)(view.LtmVirtual("/Shop/checkout_v6")).Edit(draft).SetDefaultPool(canary.Pool())
	if err := draft.Check(ctx); err != nil {
		t.Fatal(err)
	}
	after := must[*model.View](t)(draft.ResultView(ctx))
	changed := must[model.LtmVirtual](t)(after.LtmVirtual("/Shop/checkout"))
	pool := must[model.LtmPool](t)(changed.DefaultPool())
	if pool.Name() != "/Shop/old" || changed.Enabled() || changed.Destination().String() != "10.2.0.11%5:443" {
		t.Fatalf("%s %s %s", changed, pool, changed.Destination())
	}
	if !changed.IsSet("description") || server.IsSet("description") {
		t.Fatal("empty text is not the same as unset")
	}
	if _, err := pool.Member("/Common/web9:8443"); err != nil {
		t.Fatal(err)
	}
	added := must[model.LtmPool](t)(after.LtmPool("/Shop/canary"))
	if member := must[model.LtmPoolMember](t)(added.Member("/Common/web9:9443")); member.Ratio() != 3 {
		t.Fatal(member.Ratio())
	}
	if len(added.Members()) != 2 || len(added.UsedBy()) != 1 || !added.UsersKnown() {
		t.Fatal(added.Members())
	}
	if blue.Name() != "/Shop/blue" || len(view.LtmPools()) != 3 {
		t.Fatal("the view changed")
	}
	if err := after.Draft().Check(ctx); err == nil {
		t.Fatal("a preview cannot be changed")
	}
}

func TestDraftsKeepTheFirstMistake(t *testing.T) {
	ctx := context.Background()
	view, other := loadCheckout(t, true), loadCheckout(t, true)
	server := must[model.LtmVirtual](t)(view.LtmVirtual("/Shop/checkout"))
	green := must[model.LtmPool](t)(other.LtmPool("/Shop/green"))
	draft := view.Draft()
	server.Edit(draft).SetDefaultPool(green).ClearDescription()
	draft.Rename(server, "bad")
	if err := draft.Check(ctx); !errors.Is(err, model.ErrOtherView) {
		t.Fatal(err)
	}
	draft = view.Draft()
	server.Edit(draft).SetDefaultPool(view.Draft().AddLtmPool("/Shop/x").Pool())
	if err := draft.Check(ctx); !errors.Is(err, model.ErrOtherView) {
		t.Fatal(err)
	}
	draft = view.Draft()
	server.Edit(draft).SetDefaultPool(model.LtmPool{})
	if err := draft.Check(ctx); !errors.Is(err, model.ErrOtherView) {
		t.Fatal(err)
	}
	draft = view.Draft()
	draft.Rename(server, "bad")
	var refused *bigip.APIError
	if err := draft.Check(ctx); !errors.As(err, &refused) || refused.Code != "bigip.edit.refused" {
		t.Fatal(err)
	}
}

func TestAnObjectInUseIsNotDeleted(t *testing.T) {
	ctx := context.Background()
	view := loadCheckout(t, true)
	server := must[model.LtmVirtual](t)(view.LtmVirtual("/Shop/checkout"))
	blue := must[model.LtmPool](t)(server.DefaultPool())
	draft := view.Draft()
	draft.Delete(blue)
	var refused *model.RefusedError
	if _, err := draft.Preview(ctx, model.PlanOptions{}); !errors.As(err, &refused) || len(refused.Refusals) != 1 {
		t.Fatal(err)
	}
	first := refused.Refusals[0]
	if first.Reason != model.RefusedInUse || first.Object != blue.Ref() || first.Users[0] != (model.User{server.Ref(), "default-pool"}) {
		t.Fatal(first)
	}
	server.Edit(draft).ClearDefaultPool()
	plan := must[*model.ChangePlan](t)(draft.Preview(ctx, model.PlanOptions{}))
	if len(plan.Steps) != 2 || plan.Steps[1].Action != model.ChangeDelete {
		t.Fatal(plan.Steps)
	}
	draft = view.Draft()
	draft.Rename(server, "/Shop/web")
	var blocked *model.BlockedError
	if _, err := draft.Preview(ctx, model.PlanOptions{}); !errors.As(err, &blocked) || blocked.Reason != "cannot_coexist" {
		t.Fatal(err)
	}
	if _, err := draft.Preview(ctx, model.PlanOptions{Move: []string{"ltm virtual"}}); err != nil {
		t.Fatal(err)
	}
	draft = view.Draft()
	draft.Rename(must[model.LtmPool](t)(view.LtmPool("/Shop/green")), "/Shop/new")
	rule := must[model.Object](t)(view.Get(model.ObjectRef{Kind: "ltm rule", Name: "/Shop/route"}))
	if _, err := draft.Preview(ctx, model.PlanOptions{}); !errors.As(err, &blocked) || blocked.Reason != "still_named" || blocked.Objects[0] != rule.Ref() {
		t.Fatal(err)
	}
	draft.Reviewed(rule)
	if plan := must[*model.ChangePlan](t)(draft.Preview(ctx, model.PlanOptions{})); len(plan.Review) != 1 {
		t.Fatal(plan)
	}
}
