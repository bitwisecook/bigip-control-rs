// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package objects_test

import (
	"context"
	"errors"
	"slices"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

func lab(t *testing.T) (*native.FixtureDevice, *native.Device) {
	t.Helper()
	fixture := must[*native.FixtureDevice](t)(native.NewFixturePool("/Shop/web", []native.FixtureMember{{Name: "/Shop/web1:80", Ratio: 2}}))
	t.Cleanup(func() { _ = fixture.Close() })
	connection := must[*native.Connection](t)(native.Fixture(fixture))
	t.Cleanup(func() { _ = connection.Close() })
	drivers := native.Drivers{"lab": {native.RestDriver{Connection: connection}}}
	adaptor := must[*native.Adaptor](t)(native.Open(context.Background(), drivers, native.Providers{}))
	t.Cleanup(func() { _ = adaptor.Close() })
	device := must[*native.Device](t)(adaptor.Device("lab"))
	t.Cleanup(func() { _ = device.Close() })
	return fixture, device
}

func TestAnEditChangesAPart(t *testing.T) {
	ctx := context.Background()
	fixture, device := lab(t)
	view := must[*native.View](t)(device.Load(ctx, native.LoadOptions{Keys: []native.Key{objects.At[objects.LTMPool]("/Shop/web").NativeKey()}}))
	pool := must[objects.LTMPool](t)(objects.Get[objects.LTMPool](view, "/Shop/web"))
	member, ok := must[objects.Parts[objects.LTMPoolMembers]](t)(pool.Members()).Get("/Shop/web1:80")
	if !ok || must[int64](t)(member.Ratio()) != 2 {
		t.Fatalf("the member is %v", member)
	}
	if _, err := objects.All[objects.LTMVirtual](view); err == nil {
		t.Error("a kind that the load did not read gave no error")
	}
	if _, err := objects.Get[objects.LTMVirtual](view, "/Shop/web"); err == nil || errors.Is(err, bigip.ErrNotFound) {
		t.Errorf("an object that the load did not read gave %v", err)
	}

	tx := must[*native.Transaction](t)(device.Transaction("ratio-1"))
	defer tx.Close()
	// A member without a partition is in the partition of its pool.
	objects.EditLTMPool(tx, pool).Members("web1:80").SetRatio(5)
	outcome := must[*native.Outcome](t)(tx.Commit(ctx))
	defer outcome.Close()
	if ratio, _ := fixture.Ratio("/Shop/web", "/Shop/web1:80"); !outcome.Committed() || ratio != 5 {
		t.Errorf("the ratio is %d", ratio)
	}
}

func TestAWrongEditStopsTheTransaction(t *testing.T) {
	ctx := context.Background()
	fixture, device := lab(t)
	tx := must[*native.Transaction](t)(device.Transaction("wrong-1"))
	defer tx.Close()
	pool := objects.At[objects.LTMPool]("/Shop/web")
	objects.EditLTMPool(tx, pool).
		SetServiceDownAction("explode").
		Members("web1:80").SetRatio(5)
	if tx.Err() == nil {
		t.Fatal("a word that the field does not have is no error")
	}
	if _, err := tx.Preview(); !errors.Is(err, bigip.ErrInvalid) {
		t.Errorf("the preview gave %v", err)
	}
	if _, err := tx.Commit(ctx); !errors.Is(err, bigip.ErrInvalid) {
		t.Errorf("the commit gave %v", err)
	}
	if fixture.Writes() != 0 {
		t.Error("the device got a change")
	}
}

type change struct {
	path  []string
	value string
}

// recorder keeps the edits.
type recorder struct {
	changes []change
	err     error
}

func (tx *recorder) Set(_ native.Key, path []string, value native.Value) error {
	tx.changes = append(tx.changes, change{path, value.String()})
	return nil
}

func (tx *recorder) Clear(_ native.Key, path []string) error {
	tx.changes = append(tx.changes, change{path, "clear"})
	return nil
}

func (tx *recorder) Secret(_ native.Key, path []string, token secret.SecretToken) error {
	tx.changes = append(tx.changes, change{path, token.Secret})
	return nil
}

func (tx *recorder) Delete(key native.Key) error {
	tx.changes = append(tx.changes, change{nil, key.String()})
	return nil
}

func (tx *recorder) Fail(err error) { tx.err = err }

func TestEachEditHasTheValueOfItsField(t *testing.T) {
	var tx recorder
	http := objects.At[objects.LTMMonitorHTTP]("/Common/http")
	tcp := objects.At[objects.LTMMonitorTCP]("/Common/tcp")
	pool := objects.At[objects.LTMPool]("/Shop/web")
	objects.EditLTMPool(&tx, pool).
		SetDescription("shop").
		SetMinActiveMembers(2).
		SetAllowSnat(false).
		SetServiceDownAction(objects.LTMPoolServiceDownActionReset).
		SetMonitor(objects.AtLeast(1, http, tcp)).
		ClearSlowRampTime().
		RemoveMembers("web2:80")
	objects.EditLTMVirtual(&tx, objects.At[objects.LTMVirtual]("/Shop/checkout")).SetDefaultPool(pool)
	want := []change{
		{[]string{"description"}, "shop"},
		{[]string{"min-active-members"}, "2"},
		{[]string{"allow-snat"}, "no"},
		{[]string{"service-down-action"}, "reset"},
		{[]string{"monitor"}, "min 1 of { /Common/http /Common/tcp }"},
		{[]string{"slow-ramp-time"}, "clear"},
		{nil, "ltm/pool/members /Shop/web2:80"},
		{[]string{"default-pool"}, "/Shop/web"},
	}
	if !slices.EqualFunc(tx.changes, want, func(a, b change) bool { return a.value == b.value && slices.Equal(a.path, b.path) }) || tx.err != nil {
		t.Errorf("got %v, error %v", tx.changes, tx.err)
	}
}

func TestANumberOrAWord(t *testing.T) {
	if value, ok := objects.Int(5).Int(); !ok || value != 5 {
		t.Error("an integer")
	}
	if _, ok := objects.Word("indefinite").Int(); ok {
		t.Error("a word is no integer")
	}
	if text := objects.Word("indefinite").String(); text != "indefinite" {
		t.Error(text)
	}
	if minimum, ok := objects.AtLeast(2, objects.At[objects.LTMMonitorTCP]("/Common/tcp")).Minimum(); !ok || minimum != 2 {
		t.Errorf("the minimum is %d", minimum)
	}
}
