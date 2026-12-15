// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"errors"
	"net/netip"
	"os"
	"path/filepath"
	"testing"
)

const checkoutConfiguration = "../../rust/tcl-bigip-rest/tests/fixtures/objects/checkout.conf"

func loadCheckout(t *testing.T, whole bool) *View {
	t.Helper()
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to load views")
	}
	path, err := filepath.Abs(checkoutConfiguration)
	if err != nil {
		t.Fatal(err)
	}
	device := Client{Executable: bridge}.Adaptor("east", Archive(path, SCF))
	options := LoadOptions{Follow: []string{"default-pool.members"}, Whole: whole}
	return must[*View](t)(device.Load(context.Background(), "ltm/virtual", options))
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
		destination := must[Destination](t)(ParseDestination(text))
		if destination.String() != text || destination.Addr() != netip.MustParseAddr(plain) {
			t.Fatalf("%s became %s", text, destination)
		}
		stored := must[[]byte](t)(json.Marshal(map[Destination]Destination{destination: destination}))
		var back map[Destination]Destination
		if err := json.Unmarshal(stored, &back); err != nil || back[destination] != destination {
			t.Fatalf("%s became %v: %v", text, back, err)
		}
		binary := must[[]byte](t)(destination.Address().MarshalBinary())
		var address Address
		if err := address.UnmarshalBinary(binary); err != nil || address != destination.Address() {
			t.Fatalf("%s became %s: %v", destination.Address(), address, err)
		}
	}
	web := NewDestination(netip.MustParseAddr("10.0.0.1"), 443)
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
		if found, err := ParseDestination(wrong); err == nil {
			t.Fatalf("%q became %s", wrong, found)
		}
	}
}

func TestObjectRefsAreExactKeys(t *testing.T) {
	pool := ObjectRef{Kind: "ltm pool", Name: "/Common/a b in c"}
	member := ObjectRef{Kind: "ltm pool members", Name: "/Common/web1:80", Parent: pool.key()}
	stored := must[[]byte](t)(json.Marshal(map[ObjectRef]int{pool: 1, member: 2}))
	var back map[ObjectRef]int
	if err := json.Unmarshal(stored, &back); err != nil || back[pool] != 1 || back[member] != 2 {
		t.Fatalf("%s became %v: %v", stored, back, err)
	}
	if member.String() != `ltm pool "/Common/a b in c" members /Common/web1:80` {
		t.Fatal(member)
	}
}

func TestZeroObjectsAreHarmless(t *testing.T) {
	var server LtmVirtual
	if server.Name() != "" || server.Destination().IsValid() || server.Err() != nil || server.UsedBy() != nil {
		t.Fatal("a zero object has nothing")
	}
	if _, err := server.DefaultPool(); !errors.Is(err, ErrNotConfigured) {
		t.Fatal(err)
	}
}

func TestLinksLeadToObjects(t *testing.T) {
	view := loadCheckout(t, true)
	server := must[LtmVirtual](t)(view.LtmVirtual("/Shop/checkout"))
	pool := must[LtmPool](t)(server.DefaultPool())
	member := must[LtmPoolMember](t)(pool.Member("/Common/web1:8443"))
	if member.Destination() != NewDestination(netip.MustParseAddr("10.3.29.10"), 8443) || member.Ratio() != 2 {
		t.Fatalf("%s has %s and ratio %d", member, member.Destination(), member.Ratio())
	}
	if node := must[LtmNode](t)(member.Node()); node.Address().Addr != member.Destination().Addr() {
		t.Fatal(node.Address())
	}
	if parent, ok := member.Parent(); !ok || parent != Object(pool) {
		t.Fatal("a member belongs to its pool")
	}
	if server.Destination().String() != "10.2.0.10%5:443" || !server.Enabled() || server.IsSet("description") {
		t.Fatal(server.Destination())
	}
	if err := errors.Join(server.Err(), pool.Err(), member.Err()); err != nil {
		t.Fatal(err)
	}

	broken := must[LtmVirtual](t)(view.LtmVirtual("/Shop/checkout_v6"))
	_, err := broken.DefaultPool()
	if !errors.Is(err, ErrNotFound) || err.Error() != "ltm virtual /Shop/checkout_v6 default-pool -> /Shop/gone: not found" {
		t.Fatal(err)
	}
	if _, err := pool.Monitors(); !errors.Is(err, ErrNotLoaded) {
		t.Fatal(err)
	}
	if _, err := view.LtmPool("/Shop/nowhere"); !errors.Is(err, ErrNotFound) {
		t.Fatal(err)
	}
	if _, err := loadCheckout(t, false).LtmPool("/Shop/nowhere"); !errors.Is(err, ErrNotLoaded) {
		t.Fatal(err)
	}
}

func TestObjectsSayWhatUsesThem(t *testing.T) {
	view := loadCheckout(t, true)
	seen := map[Object]int{}
	for _, server := range view.LtmVirtuals() {
		if pool, err := server.DefaultPool(); err == nil {
			seen[pool]++
		}
	}
	blue := must[LtmPool](t)(view.LtmPool("/Shop/blue"))
	if seen[blue] != 1 || len(seen) != 1 {
		t.Fatal(seen)
	}
	for _, use := range must[LtmPool](t)(view.LtmPool("/Shop/green")).UsedBy() {
		switch user := use.Object.(type) {
		case LtmRule:
			if user.Name() != "/Shop/route" || !use.InText {
				t.Fatal(use)
			}
		default:
			t.Fatalf("unexpected user %s", user)
		}
	}
	policy := must[Object](t)(view.Get(ObjectRef{Kind: "ltm policy", Name: "/Shop/paths"}))
	if _, ok := policy.(GenericObject); !ok || policy.Kind() != "ltm policy" {
		t.Fatalf("%T %s", policy, policy)
	}
	other := loadCheckout(t, true)
	same := must[Object](t)(other.Get(blue.Ref()))
	if same == Object(blue) || same.Ref() != blue.Ref() {
		t.Fatal("an object belongs to its own view")
	}
}

func TestDraftsChangeNothingElse(t *testing.T) {
	ctx := context.Background()
	view := loadCheckout(t, true)
	server := must[LtmVirtual](t)(view.LtmVirtual("/Shop/checkout"))
	blue := must[LtmPool](t)(server.DefaultPool())
	node := must[LtmNode](t)(view.LtmNode("/Common/web1"))

	draft := view.Draft()
	draft.Rename(blue, "/Shop/old")
	draft.Rename(node, "/Common/web9")
	canary := draft.AddLtmPool("/Shop/canary")
	canary.AddMember(node, 9443).SetRatio(3)
	spare := draft.AddLtmNode("/Common/spare", NewAddress(netip.MustParseAddr("10.3.29.12")))
	canary.AddMember(spare.Node(), 9443)
	server.Edit(draft).SetDescription("").SetEnabled(false).
		SetDestination(NewDestination(netip.MustParseAddr("10.2.0.11"), 443).In(5))
	must[LtmVirtual](t)(view.LtmVirtual("/Shop/checkout_v6")).Edit(draft).SetDefaultPool(canary.Pool())
	if err := draft.Check(ctx); err != nil {
		t.Fatal(err)
	}
	after := must[*View](t)(draft.Preview(ctx))
	changed := must[LtmVirtual](t)(after.LtmVirtual("/Shop/checkout"))
	pool := must[LtmPool](t)(changed.DefaultPool())
	if pool.Name() != "/Shop/old" || changed.Enabled() || changed.Destination().String() != "10.2.0.11%5:443" {
		t.Fatalf("%s %s %s", changed, pool, changed.Destination())
	}
	if !changed.IsSet("description") || server.IsSet("description") {
		t.Fatal("empty text is not the same as unset")
	}
	if _, err := pool.Member("/Common/web9:8443"); err != nil {
		t.Fatal(err)
	}
	added := must[LtmPool](t)(after.LtmPool("/Shop/canary"))
	if member := must[LtmPoolMember](t)(added.Member("/Common/web9:9443")); member.Ratio() != 3 {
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
	server := must[LtmVirtual](t)(view.LtmVirtual("/Shop/checkout"))
	green := must[LtmPool](t)(other.LtmPool("/Shop/green"))
	draft := view.Draft()
	server.Edit(draft).SetDefaultPool(green).ClearDescription()
	draft.Rename(server, "bad")
	if err := draft.Check(ctx); !errors.Is(err, ErrOtherView) {
		t.Fatal(err)
	}
	draft = view.Draft()
	server.Edit(draft).SetDefaultPool(view.Draft().AddLtmPool("/Shop/x").Pool())
	if err := draft.Check(ctx); !errors.Is(err, ErrOtherView) {
		t.Fatal(err)
	}
	draft = view.Draft()
	server.Edit(draft).SetDefaultPool(LtmPool{})
	if err := draft.Check(ctx); !errors.Is(err, ErrOtherView) {
		t.Fatal(err)
	}
	draft = view.Draft()
	draft.Rename(server, "bad")
	var refused *APIError
	if err := draft.Check(ctx); !errors.As(err, &refused) || refused.Code != "edit_refused" {
		t.Fatal(err)
	}
}

func TestAnObjectInUseIsNotDeleted(t *testing.T) {
	ctx := context.Background()
	view := loadCheckout(t, true)
	server := must[LtmVirtual](t)(view.LtmVirtual("/Shop/checkout"))
	blue := must[LtmPool](t)(server.DefaultPool())
	draft := view.Draft()
	draft.Delete(blue)
	var refused *RefusedError
	if _, err := draft.Plan(ctx, PlanOptions{}); !errors.As(err, &refused) || len(refused.Refusals) != 1 {
		t.Fatal(err)
	}
	first := refused.Refusals[0]
	if first.Reason != RefusedInUse || first.Object != blue.Ref() || first.Users[0] != (User{server.Ref(), "default-pool"}) {
		t.Fatal(first)
	}
	server.Edit(draft).ClearDefaultPool()
	plan := must[*ChangePlan](t)(draft.Plan(ctx, PlanOptions{}))
	if len(plan.Steps) != 2 || plan.Steps[1].Action != ChangeDelete {
		t.Fatal(plan.Steps)
	}
	draft = view.Draft()
	draft.Rename(server, "/Shop/web")
	var blocked *BlockedError
	if _, err := draft.Plan(ctx, PlanOptions{}); !errors.As(err, &blocked) || blocked.Reason != "cannot_coexist" {
		t.Fatal(err)
	}
	if _, err := draft.Plan(ctx, PlanOptions{Move: []string{"ltm virtual"}}); err != nil {
		t.Fatal(err)
	}
	draft = view.Draft()
	draft.Rename(must[LtmPool](t)(view.LtmPool("/Shop/green")), "/Shop/new")
	rule := must[Object](t)(view.Get(ObjectRef{Kind: "ltm rule", Name: "/Shop/route"}))
	if _, err := draft.Plan(ctx, PlanOptions{}); !errors.As(err, &blocked) || blocked.Reason != "still_named" || blocked.Objects[0] != rule.Ref() {
		t.Fatal(err)
	}
	draft.Reviewed(rule)
	if plan := must[*ChangePlan](t)(draft.Plan(ctx, PlanOptions{})); len(plan.Review) != 1 {
		t.Fatal(plan)
	}
}
