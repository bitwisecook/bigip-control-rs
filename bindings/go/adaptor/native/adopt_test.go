// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"reflect"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func adopt(device *native.Device, poolKey native.Key, owner string, expected *native.View) ([]native.Claim, error) {
	return device.Adopt(context.Background(), []native.Key{poolKey}, native.Adoption{
		Owner: owner, Managed: []string{"members"}, Actor: "ops", Approval: "CHG-1", Expected: expected,
	})
}

func TestAnAdoptionIsAClaimInTheJournalAndWritesNothing(t *testing.T) {
	lab := fixture(t)
	journal := t.TempDir()
	drivers := native.Drivers{"east-a": {rest(t)(native.Fixture(lab))}}
	_, device := open(t, drivers, native.Providers{Journal: journal})
	poolKey := key(t, device, "ltm/pool", pool)
	review, err := device.Load(context.Background(), native.LoadOptions{Keys: []native.Key{poolKey}})
	if err != nil {
		t.Fatal(err)
	}
	made, err := adopt(device, poolKey, "shop", review)
	if err != nil {
		t.Fatal(err)
	}
	if len(made) != 1 {
		t.Fatalf("%d claims", len(made))
	}
	claim := made[0]
	if claim.Authority != "east-a" || claim.Key != poolKey || claim.Owner != "shop" || claim.Actor != "ops" ||
		claim.Approval != "CHG-1" || !reflect.DeepEqual(claim.Managed, []string{"members"}) {
		t.Fatalf("claim %+v", claim)
	}
	if claim.Revision == nil || claim.Digest == "" || claim.At.IsZero() {
		t.Fatalf("claim %+v", claim)
	}
	_, later := open(t, drivers, native.Providers{Journal: journal})
	found, err := later.Claims([]native.Key{poolKey})
	if err != nil {
		t.Fatal(err)
	}
	if len(found) != 1 || found[0] == nil || !reflect.DeepEqual(*found[0], claim) {
		t.Fatalf("claims %+v", found)
	}
	if lab.Writes() != 0 {
		t.Fatalf("%d writes", lab.Writes())
	}
}

func TestAClaimBlocksAnotherOwnerUntilItIsRelinquished(t *testing.T) {
	lab := fixture(t)
	_, device := openFixture(t, lab)
	poolKey := key(t, device, "ltm/pool", pool)
	ctx := context.Background()
	if _, err := adopt(device, poolKey, "shop", nil); err != nil {
		t.Fatal(err)
	}
	for _, owner := range []string{"", "billing"} {
		tx := transaction(t, device, "")
		if owner != "" {
			if err := tx.SetOwner(owner); err != nil {
				t.Fatal(err)
			}
		}
		setRatio(t, tx, poolKey, web1, 5)
		if err := tx.Load(ctx); err != nil {
			t.Fatal(err)
		}
		preview, err := tx.Preview()
		if err != nil {
			t.Fatal(err)
		}
		blockers := preview.Blockers()
		if len(blockers) != 1 {
			t.Fatalf("blockers %v", blockers)
		}
		expectCode(t, blockers[0], "bigip.ownership.other")
		_, err = tx.Commit(ctx)
		if expectCode(t, err, "bigip.ownership.other").Class != bigip.ClassConflict {
			t.Fatalf("class of %v", err)
		}
	}
	_, err := adopt(device, poolKey, "billing", nil)
	expectCode(t, err, "bigip.ownership.other")
	if lab.Writes() != 0 {
		t.Fatalf("%d writes", lab.Writes())
	}

	tx := transaction(t, device, "")
	if err := tx.SetOwner("shop"); err != nil {
		t.Fatal(err)
	}
	setRatio(t, tx, poolKey, web1, 5)
	outcome, err := tx.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if !outcome.Committed() || ratio(t, lab, web1) != 5 {
		t.Fatalf("committed %v, ratio %d", outcome.Committed(), ratio(t, lab, web1))
	}

	gone, err := device.Relinquish(ctx, []native.Key{poolKey}, "shop", "ops", "CHG-2")
	if err != nil {
		t.Fatal(err)
	}
	if len(gone) != 1 || gone[0].Owner != "shop" {
		t.Fatalf("relinquished %+v", gone)
	}
	found, err := device.Claims([]native.Key{poolKey})
	if err != nil {
		t.Fatal(err)
	}
	if len(found) != 1 || found[0] != nil {
		t.Fatalf("claims %+v", found)
	}
	_, err = device.Relinquish(ctx, []native.Key{poolKey}, "shop", "ops", "CHG-2")
	if expectCode(t, err, "bigip.ownership.none").Class != bigip.ClassNotFound {
		t.Fatalf("class of %v", err)
	}
}

func TestAnAdoptionNeedsTheObjectAsReviewed(t *testing.T) {
	lab := fixture(t)
	_, device := openFixture(t, lab)
	poolKey := key(t, device, "ltm/pool", pool)
	ctx := context.Background()
	review, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{poolKey}})
	if err != nil {
		t.Fatal(err)
	}
	tx := transaction(t, device, "")
	setRatio(t, tx, poolKey, web1, 7)
	if _, err := tx.Commit(ctx); err != nil {
		t.Fatal(err)
	}
	_, err = adopt(device, poolKey, "shop", review)
	if expectCode(t, err, "bigip.adopt.changed").Class != bigip.ClassStale {
		t.Fatalf("class of %v", err)
	}
	absent := key(t, device, "ltm/pool", "/P/none")
	_, err = device.Adopt(ctx, []native.Key{absent}, native.Adoption{Owner: "shop", Actor: "ops", Approval: "CHG-1"})
	expectCode(t, err, "bigip.adopt.absent")
	_, err = device.Adopt(ctx, []native.Key{poolKey}, native.Adoption{Owner: "shop", Actor: "ops"})
	expectCode(t, err, "bigip.adopt.invalid")
	_ = review.Close()
	_, err = adopt(device, poolKey, "shop", review)
	expectCode(t, err, "bigip.go.argument")
}
