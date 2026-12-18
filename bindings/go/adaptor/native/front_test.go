// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bytes"
	"context"
	"errors"
	"runtime"
	"sync/atomic"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

const (
	pool = "/P/checkout"
	web1 = "/P/web1:8443"
	web2 = "/P/web2:8443"
)

func fixture(t *testing.T) *native.FixtureDevice {
	t.Helper()
	device, err := native.NewFixturePool(pool, []native.FixtureMember{{Name: web1, Ratio: 2}, {Name: web2, Ratio: 1}})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = device.Close() })
	return device
}

func ratio(t *testing.T, device *native.FixtureDevice, member string) int64 {
	t.Helper()
	value, ok := device.Ratio(pool, member)
	if !ok {
		t.Fatalf("the fixture has no member %s", member)
	}
	return value
}

func open(t *testing.T, profiles native.Profiles, providers native.Providers) (*native.Adaptor, *native.Device) {
	t.Helper()
	adaptor, err := native.Open(profiles, providers)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = adaptor.Close() })
	device, err := adaptor.Device("east-a")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = device.Close() })
	if device.Authority() != "east-a" {
		t.Fatalf("authority %q", device.Authority())
	}
	return adaptor, device
}

func openFixture(t *testing.T, lab *native.FixtureDevice) (*native.Adaptor, *native.Device) {
	t.Helper()
	return open(t, native.Profiles{"east-a": native.Fixture(lab)}, native.Providers{})
}

func key(t *testing.T, device *native.Device, kind, path string) native.Key {
	t.Helper()
	made, err := device.Key(kind, path)
	if err != nil {
		t.Fatal(err)
	}
	return made
}

func transaction(t *testing.T, device *native.Device, requestID string) *native.Transaction {
	t.Helper()
	tx, err := device.Transaction(requestID)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = tx.Close() })
	return tx
}

func setRatio(t *testing.T, tx *native.Transaction, poolKey native.Key, member string, value int64) {
	t.Helper()
	if err := tx.Set(poolKey, []string{"members", member, "ratio"}, native.Integer(value)); err != nil {
		t.Fatal(err)
	}
}

func expectCode(t *testing.T, err error, code string) *bigip.Error {
	t.Helper()
	var problem *bigip.Error
	if !errors.As(err, &problem) {
		t.Fatalf("expected %s, got %T %v", code, err, err)
	}
	if problem.Code != code {
		t.Fatalf("expected %s, got %s: %s", code, problem.Code, problem.Message)
	}
	return problem
}

func TestALoadGivesATypedView(t *testing.T) {
	lab := fixture(t)
	_, device := openFixture(t, lab)
	poolKey := key(t, device, "ltm/pool", pool)
	if poolKey != (native.Key{Kind: "ltm/pool", Name: pool}) {
		t.Fatalf("key %v", poolKey)
	}

	view, err := device.Load(context.Background(), native.LoadOptions{Keys: []native.Key{poolKey}})
	if err != nil {
		t.Fatal(err)
	}
	if view.Len() != 1 || view.Authority() != "east-a" {
		t.Fatalf("view of %d objects for %q", view.Len(), view.Authority())
	}
	observed, ok := view.Get(poolKey)
	if !ok || observed.Presence() != native.Present || observed.Source() != "rest" {
		t.Fatalf("observation %v %v %q", ok, observed.Presence(), observed.Source())
	}
	mode, ok := observed.Field("load-balancing-mode")
	if text, isText := mode.Value.Text(); !ok || mode.State != native.Known || mode.Value.Kind() != native.TextValue || !isText || text == "" {
		t.Fatalf("load-balancing-mode %+v", mode)
	}
	parts := observed.Parts()
	if len(parts) != 2 {
		t.Fatalf("%d parts", len(parts))
	}
	web1Ratio, ok := parts[0].Observation.Field("ratio")
	if got, isInteger := web1Ratio.Value.Integer(); !ok || !isInteger || got != 2 {
		t.Fatalf("ratio of the first member %+v", web1Ratio)
	}
	members, ok := observed.Field("members")
	items := members.Value.Items()
	if first, _ := items[0].Text(); !ok || members.Value.Kind() != native.ListValue || len(items) != 2 || first != web1 {
		t.Fatalf("members %+v", members)
	}

	_, err = device.Load(context.Background(), native.LoadOptions{})
	if problem := expectCode(t, err, "bigip.c.argument"); problem.Class != bigip.ClassInvalid || !errors.Is(err, bigip.ErrInvalid) {
		t.Fatalf("class %s", problem.Class)
	}
	if _, err := device.Key("ltm/no-such-kind", "/P/x"); err == nil {
		t.Fatal("an unknown kind has a key")
	}
}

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

	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	preview, err := tx.Preview()
	if err != nil {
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

// forward is a driver of the program: it gives each request to the fixture,
// and can wait before a write.
func forward(lab *native.FixtureDevice, pause time.Duration, calls *atomic.Int64) native.Driver {
	return native.DriverFunc(func(ctx context.Context, request *native.Request) (*native.Response, error) {
		calls.Add(1)
		if pause > 0 && request.Method != "GET" {
			time.Sleep(pause)
		}
		return lab.Send(ctx, request)
	})
}

func TestADriverOfTheProgramCarriesASecret(t *testing.T) {
	ctx := context.Background()
	plain := fixture(t)
	lab, err := plain.Verified()
	if err != nil {
		t.Fatal(err)
	}
	defer lab.Close()
	if err := lab.AddMonitor("/P/probe", 5); err != nil {
		t.Fatal(err)
	}
	var calls atomic.Int64
	resolver := secret.SecretResolverFunc(func(_ context.Context, lookup secret.SecretLookup) ([]byte, error) {
		if lookup.Location != "probe-v1" {
			return nil, secret.ErrSecretNotFound
		}
		return []byte("dummy-one"), nil
	})
	_, device := open(t, native.Profiles{"east-a": native.REST(forward(lab, 0, &calls), true)},
		native.Providers{Secrets: resolver})
	probe := key(t, device, "ltm/monitor/http", "/P/probe")

	tx := transaction(t, device, "")
	if err := tx.Secret(probe, []string{"password"}, secret.SecretToken{Secret: "probe-v1"}); err != nil {
		t.Fatal(err)
	}
	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	preview, err := tx.Preview()
	if err != nil {
		t.Fatal(err)
	}
	if bytes.Contains(preview.JSON(), []byte("dummy")) {
		t.Fatal("the preview has the value of the secret")
	}
	outcome, err := tx.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() || !lab.HasPassword("/P/probe") || calls.Load() == 0 {
		t.Fatalf("committed %v, password %v, calls %d", outcome.Committed(), lab.HasPassword("/P/probe"), calls.Load())
	}

	_, err = outcome.Revert(ctx)
	expectCode(t, err, "bigip.revert.irreversible")
}

func TestAContextEndsTheWaitAndNotTheRun(t *testing.T) {
	lab := fixture(t)
	var calls atomic.Int64
	_, device := open(t, native.Profiles{"east-a": native.REST(forward(lab, 150*time.Millisecond, &calls), false)},
		native.Providers{})
	poolKey := key(t, device, "ltm/pool", pool)
	tx := transaction(t, device, "late")
	setRatio(t, tx, poolKey, web1, 6)

	ctx, cancel := context.WithTimeout(context.Background(), 50*time.Millisecond)
	defer cancel()
	outcome, err := tx.Commit(ctx)
	var waited *native.WaitError
	if outcome != nil || !errors.Is(err, context.DeadlineExceeded) || !errors.As(err, &waited) {
		t.Fatalf("commit gave %v, %T %v", outcome, err, err)
	}
	if bigip.Retryable(err) {
		t.Fatal("the end of a wait is retryable")
	}

	var run *native.Run
	for range 100 {
		if found, ok := tx.Run(); ok {
			run = found
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if run == nil {
		t.Fatal("no run after the wait ended")
	}
	defer run.Close()
	if waited.Run != "" && waited.Run != run.ID() {
		t.Fatalf("the wait names run %s, the transaction %s", waited.Run, run.ID())
	}
	outcome, err = run.Outcome(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() || ratio(t, lab, web1) != 6 || lab.Commits() != 1 {
		t.Fatalf("committed %v, ratio %d, commits %d", outcome.Committed(), ratio(t, lab, web1), lab.Commits())
	}
}

func TestACancelEndsTheWaitAtOnce(t *testing.T) {
	lab := fixture(t)
	var calls atomic.Int64
	_, device := open(t, native.Profiles{"east-a": native.REST(forward(lab, 150*time.Millisecond, &calls), false)},
		native.Providers{})
	poolKey := key(t, device, "ltm/pool", pool)
	tx := transaction(t, device, "cancelled")
	setRatio(t, tx, poolKey, web1, 4)

	ctx, cancel := context.WithCancel(context.Background())
	time.AfterFunc(30*time.Millisecond, cancel)
	started := time.Now()
	_, err := tx.Commit(ctx)
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("commit gave %T %v", err, err)
	}
	if waited := time.Since(started); waited > 140*time.Millisecond {
		t.Fatalf("the wait took %v after the cancel", waited)
	}
	run, ok := tx.Run()
	for range 100 {
		if ok {
			break
		}
		time.Sleep(10 * time.Millisecond)
		run, ok = tx.Run()
	}
	if !ok {
		t.Fatal("no run after the cancel")
	}
	defer run.Close()
	outcome, err := run.Outcome(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() || ratio(t, lab, web1) != 4 {
		t.Fatalf("committed %v, ratio %d", outcome.Committed(), ratio(t, lab, web1))
	}
}

func TestADriverThatPanicsSettlesOneTime(t *testing.T) {
	for name, fail := range map[string]func(){
		"panic":  func() { panic("a fault in the driver") },
		"Goexit": runtime.Goexit,
	} {
		t.Run(name, func(t *testing.T) {
			lab := fixture(t)
			var calls atomic.Int64
			driver := native.DriverFunc(func(context.Context, *native.Request) (*native.Response, error) {
				calls.Add(1)
				fail()
				return nil, nil
			})
			_, device := open(t, native.Profiles{"east-a": native.REST(driver, false)}, native.Providers{})
			poolKey := key(t, device, "ltm/pool", pool)
			before := native.Settlements()
			_, err := device.Load(context.Background(), native.LoadOptions{Keys: []native.Key{poolKey}})
			if err == nil {
				t.Fatal("a load through a driver that fails succeeded")
			}
			var problem *bigip.Error
			if !errors.As(err, &problem) {
				t.Fatalf("load gave %T %v", err, err)
			}
			if settled := native.Settlements() - before; calls.Load() == 0 || settled != uint64(calls.Load()) {
				t.Fatalf("%d calls settled %d times", calls.Load(), settled)
			}
			if lab.Writes() != 0 {
				t.Fatal("the fixture got a write")
			}
		})
	}
}

func TestAFinaliserFreesAForgottenHandle(t *testing.T) {
	lab := fixture(t)
	func() {
		adaptor, err := native.Open(native.Profiles{"east-a": native.Fixture(lab)}, native.Providers{})
		if err != nil {
			t.Fatal(err)
		}
		device, err := adaptor.Device("east-a")
		if err != nil {
			t.Fatal(err)
		}
		tx, err := device.Transaction("forgotten")
		if err != nil {
			t.Fatal(err)
		}
		poolKey, err := device.Key("ltm/pool", pool)
		if err != nil {
			t.Fatal(err)
		}
		if err := tx.Set(poolKey, []string{"members", web1, "ratio"}, native.Integer(9)); err != nil {
			t.Fatal(err)
		}
	}()
	for range 3 {
		runtime.GC()
	}
	// A draft without a submit is discarded.
	if ratio(t, lab, web1) != 2 || lab.Writes() != 0 {
		t.Fatal("a forgotten transaction changed the device")
	}
}

func TestClosedHandlesRefuseCalls(t *testing.T) {
	lab := fixture(t)
	adaptor, device := openFixture(t, lab)
	poolKey := key(t, device, "ltm/pool", pool)
	tx := transaction(t, device, "after-close")
	if err := device.Close(); err != nil {
		t.Fatal(err)
	}
	// A transaction keeps its device.
	setRatio(t, tx, poolKey, web1, 3)
	if _, err := device.Key("ltm/pool", pool); !errors.Is(err, bigip.ErrInvalid) {
		t.Fatalf("a closed device gave %v", err)
	}
	_ = adaptor.Close()
	if _, err := adaptor.Device("east-a"); !errors.Is(err, bigip.ErrInvalid) {
		t.Fatalf("a closed adaptor gave %v", err)
	}
	outcome, err := tx.Commit(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if ratio(t, lab, web1) != 3 {
		t.Fatal("the commit after Close of the adaptor did not apply")
	}
}
