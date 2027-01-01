// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bytes"
	"context"
	"errors"
	"strings"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func TestATransactionCommitsAndReverts(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	adaptor, device := openFixture(t, lab)
	poolKey := key(t, device, "ltm/pool", pool)
	tx := transaction(t, device, "change-1")
	if tx.RequestID() != "change-1" {
		t.Fatalf("request ID %q", tx.RequestID())
	}
	setRatio(t, tx, poolKey, web1, 5)
	expectCode(t, tx.Set(poolKey, []string{"members", web1, "ratio"}, native.Value{}), "bigip.c.argument")

	preview, err := tx.Preview()
	if err != nil {
		t.Fatal(err)
	}
	if preview.Ready() || !bytes.Contains(preview.JSON(), []byte(`"requirements":["ltm pool `+pool+`"]`)) {
		t.Fatalf("preview before the load: ready %v, %s", preview.Ready(), preview.JSON())
	}
	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	if preview, err = tx.Preview(); err != nil {
		t.Fatal(err)
	}
	changes := preview.Changes()
	if !preview.Ready() || len(changes) != 1 || len(preview.Digest()) != 64 {
		t.Fatalf("preview ready %v with %d changes", preview.Ready(), len(changes))
	}
	change := changes[0]
	before, _ := change.Before.Integer()
	after, _ := change.Value.Integer()
	if change.Classification != "managed_change" || change.Key != poolKey || len(change.Path) != 3 ||
		change.Path[1] != web1 || before != 2 || change.Operation != "set" || after != 5 {
		t.Fatalf("change %+v", change)
	}

	if _, ok := tx.Run(); ok {
		t.Fatal("a run before admission")
	}
	outcome, err := tx.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() || outcome.Attempt() == "" || ratio(t, lab, web1) != 5 || ratio(t, lab, web2) != 1 {
		t.Fatalf("outcome committed %v, ratio %d", outcome.Committed(), ratio(t, lab, web1))
	}

	run, ok := tx.Run()
	if !ok {
		t.Fatal("no run after the commit")
	}
	defer run.Close()
	found, err := adaptor.Run(ctx, run.ID())
	if err != nil {
		t.Fatal(err)
	}
	defer found.Close()
	status, err := found.Status(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if status.State != "committed" || status.ID != run.ID() {
		t.Fatalf("status %+v", status)
	}
	if ofOutcome := outcome.Run(); ofOutcome == nil || ofOutcome.ID() != run.ID() {
		t.Fatal("the outcome has another run")
	}

	reverted, err := outcome.Revert(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer reverted.Close()
	if !reverted.Committed() || ratio(t, lab, web1) != 2 {
		t.Fatalf("revert committed %v, ratio %d", reverted.Committed(), ratio(t, lab, web1))
	}
	if _, err := adaptor.Recover(ctx); err != nil {
		t.Fatal(err)
	}
}

func TestANamedEntryIsAddedOrDeleted(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	_, device := openFixture(t, lab)
	poolKey := key(t, device, "ltm/pool", pool)
	const members = "ltm/pool/members"
	web3 := poolKey.Part(members, "/P/web3:8443")
	if parent, ok := web3.Parent(); !ok || parent != poolKey {
		t.Fatalf("parent %v", parent)
	}
	if _, ok := poolKey.Parent(); ok {
		t.Fatal("a pool has no parent")
	}
	if web3 == key(t, device, "ltm/pool", "/P/other").Part(members, web3.Name) {
		t.Fatal("the member of another pool has the same key")
	}

	// The key of a part from a view names the same member.
	view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{poolKey}})
	if err != nil {
		t.Fatal(err)
	}
	loaded, _ := view.Get(poolKey)
	member, _ := loaded.Part(web1)
	if member.Key() != poolKey.Part(members, web1) {
		t.Fatalf("key %v", member.Key())
	}
	tx := transaction(t, device, "members-1")
	if err := tx.Add(web3, map[string]native.Value{"ratio": native.Integer(5)}); err != nil {
		t.Fatal(err)
	}
	if err := tx.Delete(member.Key()); err != nil {
		t.Fatal(err)
	}
	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	preview, err := tx.Preview()
	if err != nil {
		t.Fatal(err)
	}
	changes := preview.Changes()
	if !preview.Ready() || len(changes) != 2 || changes[0].Key != web3 || changes[1].Key != member.Key() {
		t.Fatalf("preview %+v", changes)
	}
	outcome, err := tx.Commit(ctx)
	if err != nil || !outcome.Committed() {
		t.Fatalf("commit %+v: %v", outcome, err)
	}
	if ratio(t, lab, web3.Name) != 5 || ratio(t, lab, web2) != 1 {
		t.Fatal("the pool did not change")
	}
}

func TestAnOwnerThatTrafficUsesChangesByCopyOrInPlace(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	if err := lab.AddPortal("/P/portal"); err != nil {
		t.Fatal(err)
	}
	if err := lab.Serve("/P/vs", "/P/portal"); err != nil {
		t.Fatal(err)
	}
	_, device := openFixture(t, lab)
	item := key(t, device, "apm/policy/policy-item", "/P/portal_ent")
	profile := key(t, device, "apm/profile/access", "/P/portal")

	tx := transaction(t, device, "")
	if err := tx.Set(item, []string{"caption"}, native.Text("Begin")); err != nil {
		t.Fatal(err)
	}
	if problem := expectCode(t, tx.Activation(profile, "maybe"), "bigip.c.argument"); problem.Class != bigip.ClassInvalid {
		t.Fatalf("class %s", problem.Class)
	}
	if err := tx.Activation(profile, "in-place"); err != nil {
		t.Fatal(err)
	}
	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	preview, err := tx.Preview()
	if err != nil {
		t.Fatal(err)
	}
	if !preview.Ready() {
		t.Fatalf("the preview is not ready: %v", preview.Blockers())
	}
	owners := preview.InPlace()
	if len(owners) != 1 {
		t.Fatalf("expected one owner in place, got %v", owners)
	}
	if owner := expectCode(t, owners[0], "bigip.activation.in-place"); !strings.Contains(owner.Message, "before the switch") {
		t.Fatalf("the effect: %s", owner.Message)
	}
	outcome, err := tx.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	// In place: the virtual server keeps the profile, with no copy.
	if !outcome.Committed() || lab.VirtualProfiles("/P/vs") != 2 {
		t.Fatalf("committed %v, profiles %d", outcome.Committed(), lab.VirtualProfiles("/P/vs"))
	}
	if copied, err := device.PresentCopy(ctx, profile); err != nil || copied != nil {
		t.Fatalf("the copy of a profile with no copy: %v, %v", copied, err)
	}

	// An edit of an original can follow its copy.
	first := transaction(t, device, "")
	if err := errors.Join(
		first.Activation(profile, "copy"),
		first.Set(item, []string{"caption"}, native.Text("First")),
		first.Load(ctx),
	); err != nil {
		t.Fatal(err)
	}
	changed, err := first.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer changed.Close()
	copied, err := device.PresentCopy(ctx, profile)
	if err != nil {
		t.Fatal(err)
	}
	if copied == nil || !strings.HasPrefix(copied.Key.Name, "/P/portal_g") || copied.Version == "" {
		t.Fatalf("the copy: %+v", copied)
	}
	second := transaction(t, device, "")
	if err := errors.Join(
		second.FollowCopies(),
		second.Set(item, []string{"caption"}, native.Text("Second")),
		second.Load(ctx),
	); err != nil {
		t.Fatal(err)
	}
	followed, err := second.Preview()
	if err != nil {
		t.Fatal(err)
	}
	if !followed.Ready() {
		t.Fatalf("the followed change: %v", followed.Blockers())
	}

	// A kind without a choice of activation is a blocker.
	tx = transaction(t, device, "")
	if err := tx.Activation(key(t, device, "ltm/pool", pool), "copy"); err != nil {
		t.Fatal(err)
	}
	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	if preview, err = tx.Preview(); err != nil {
		t.Fatal(err)
	}
	if blockers := preview.Blockers(); preview.Ready() || len(blockers) != 1 {
		t.Fatalf("expected one blocker, got %v", blockers)
	} else {
		expectCode(t, blockers[0], "bigip.activation.kind")
	}
}

func TestEditsConvergePendingAndAStoredPreview(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	_, device := openFixture(t, lab)
	poolKey := key(t, device, "ltm/pool", pool)

	later := transaction(t, device, "")
	if later.RequestID() == "" {
		t.Fatal("the library gave no request ID")
	}
	if err := later.Converge(poolKey, map[string]native.Value{"description": native.Pending("the cloud address")}, nil); err != nil {
		t.Fatal(err)
	}
	if err := later.Load(ctx); err != nil {
		t.Fatal(err)
	}
	_, err := later.Qualify(ctx)
	expectCode(t, err, "bigip.preview.pending")

	planned := transaction(t, device, "plan-1")
	setRatio(t, planned, poolKey, web1, 7)
	if err := planned.Load(ctx); err != nil {
		t.Fatal(err)
	}
	stored, err := planned.Stored()
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Contains(stored, []byte(`"digest"`)) {
		t.Fatalf("stored form %s", stored)
	}

	_, again := openFixture(t, lab)
	restored, err := again.Restore(stored)
	if err != nil {
		t.Fatal(err)
	}
	defer restored.Close()
	outcome, err := restored.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() || ratio(t, lab, web1) != 7 {
		t.Fatalf("restored commit %v, ratio %d", outcome.Committed(), ratio(t, lab, web1))
	}
	if _, err := again.Restore([]byte(`{"version":0}`)); err == nil {
		t.Fatal("a stored form of version 0 restored")
	}
}
