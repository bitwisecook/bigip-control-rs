// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bytes"
	"context"
	"errors"
	"runtime"
	"strings"
	"sync"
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
	adaptor, err := native.Open(context.Background(), profiles, providers)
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

func TestAnOrderedProfileReadsAndWritesThroughItsFirstDriver(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	_, device := open(t, native.Profiles{
		"east-a": native.Ordered(native.FixtureTmsh(lab), native.Fixture(lab)),
	}, native.Providers{})
	poolKey := key(t, device, "ltm/pool", pool)

	// The first driver answers, and gives each field that it reads.
	view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{poolKey}})
	if err != nil {
		t.Fatal(err)
	}
	observed, ok := view.Get(poolKey)
	if !ok || observed.Source() != "tmsh" {
		t.Fatalf("observation %v from %q", ok, observed.Source())
	}
	fields := observed.Fields()
	if len(fields) == 0 || observed.SourceOf(fields[0].Name) != "tmsh" {
		t.Fatalf("%d fields, the first from %q", len(fields), observed.SourceOf(fields[0].Name))
	}
	if sources := observed.Sources(); len(sources) != 0 {
		t.Fatalf("sources %v", sources)
	}
	for _, difference := range view.Differences() {
		if difference.Source != "tmsh" || len(difference.Others) == 0 {
			t.Fatalf("difference %+v", difference)
		}
		// The object or the part of the key gives the same difference.
		holder := observed
		for _, part := range observed.Parts() {
			if part.Observation.Key() == difference.Key {
				holder = part.Observation
			}
		}
		if others := holder.Differences()[difference.Field]; len(others) != len(difference.Others) {
			t.Fatalf("difference %+v, the observation gives %+v", difference, others)
		}
	}

	// tmsh carries the whole change, so it is one switch and has no groups.
	tx := transaction(t, device, "ordered-1")
	setRatio(t, tx, poolKey, web1, 5)
	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	preview, err := tx.Preview()
	if err != nil {
		t.Fatal(err)
	}
	if groups := preview.Groups(); len(groups) != 0 {
		t.Fatalf("groups %+v", groups)
	}
	if err := tx.AcceptOrdered(); err != nil {
		t.Fatal(err)
	}
	outcome, err := tx.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() || ratio(t, lab, web1) != 5 {
		t.Fatalf("outcome committed %v, ratio %d", outcome.Committed(), ratio(t, lab, web1))
	}
	outcome.AcceptOrdered()

	// A part of an ordered profile is REST or tmsh.
	_, err = native.Open(ctx, native.Profiles{
		"east-a": native.Ordered(native.Fixture(lab), native.Archive("a.scf", nil)),
	}, native.Providers{})
	expectCode(t, err, "bigip.profile.drivers")
}

// switchTransaction sets the caption of the entry item of the portal and the
// ratio of web1, so that the plan has a switch.
func switchTransaction(t *testing.T, device *native.Device, requestID, caption string, value int64) *native.Transaction {
	t.Helper()
	tx := transaction(t, device, requestID)
	item := key(t, device, "apm/policy/policy-item", "/P/portal_ent")
	if err := tx.Set(item, []string{"caption"}, native.Text(caption)); err != nil {
		t.Fatal(err)
	}
	setRatio(t, tx, key(t, device, "ltm/pool", pool), web1, value)
	return tx
}

func TestAPreparedTransactionSwitchesOnCommitOrStops(t *testing.T) {
	ctx := context.Background()
	lab := fixture(t)
	if err := lab.AddPortal("/P/portal"); err != nil {
		t.Fatal(err)
	}
	_, device := openFixture(t, lab)

	tx := switchTransaction(t, device, "prepare-1", "Begin", 7)
	if err := tx.SetHoldLimit(120 * time.Second); err != nil {
		t.Fatal(err)
	}
	expectCode(t, tx.SetHoldLimit(-time.Second), "bigip.go.argument")
	prepared, err := tx.Prepare(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer prepared.Close()
	if ratio(t, lab, web1) != 2 || lab.Locks() != 6 {
		t.Fatalf("after prepare: ratio %d, locks %d", ratio(t, lab, web1), lab.Locks())
	}
	if preview := prepared.Preview(); preview == nil || !preview.Ready() {
		t.Fatal("the prepared preview is not ready")
	}
	run := prepared.Run()
	if run == nil {
		t.Fatal("a prepared transaction has no run")
	}
	defer run.Close()
	status, err := run.Status(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if status.State != "prepared" {
		t.Fatalf("status %+v", status)
	}
	outcome, err := prepared.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() || ratio(t, lab, web1) != 7 || lab.Locks() != 0 {
		t.Fatalf("after commit: committed %v, ratio %d, locks %d", outcome.Committed(), ratio(t, lab, web1), lab.Locks())
	}
	// Commit uses the handle up.
	_, err = prepared.Stop(ctx)
	if problem := expectCode(t, err, "bigip.prepare.done"); problem.Class != bigip.ClassConflict {
		t.Fatalf("class %s", problem.Class)
	}

	// A stop gives up the locks and leaves traffic alone.
	second, err := switchTransaction(t, device, "prepare-2", "Again", 3).Prepare(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer second.Close()
	stopped, err := second.Stop(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if stopped.State != "stopped" || ratio(t, lab, web1) != 7 || lab.Locks() != 0 {
		t.Fatalf("after stop: status %+v, ratio %d, locks %d", stopped, ratio(t, lab, web1), lab.Locks())
	}
	if prepared.Close() != nil || prepared.Run() != nil || prepared.Preview() != nil {
		t.Fatal("a closed prepared transaction gave its run or its preview")
	}
	expectCode(t, func() error { _, err := prepared.Commit(ctx); return err }(), "bigip.go.closed")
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

// forward is a driver of the program: it gives each request to the fixture.
func forward(lab *native.FixtureDevice, calls *atomic.Int64) native.Driver {
	return native.DriverFunc(func(ctx context.Context, request *native.Request) (*native.Response, error) {
		calls.Add(1)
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
	_, device := open(t, native.Profiles{"east-a": native.REST(forward(lab, &calls), true)},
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
	// No record gives the secret that it replaces, so the step has no inverse:
	// the preview says so, and the commit needs an accept.
	steps := preview.Irreversible()
	if len(steps) != 1 {
		t.Fatalf("expected one step without an inverse, got %v", steps)
	}
	if step := expectCode(t, steps[0], "bigip.preview.irreversible"); !strings.Contains(step.Message, "password") {
		t.Fatalf("the reason does not name the field: %s", step.Message)
	}
	_, err = tx.Commit(ctx)
	expectCode(t, err, "bigip.qualify.irreversible")
	if lab.HasPassword("/P/probe") {
		t.Fatal("a refused commit wrote the secret")
	}
	if err := tx.AcceptIrreversible(); err != nil {
		t.Fatal(err)
	}
	if err := tx.ForbidIrreversible(); err != nil {
		t.Fatal(err)
	}
	_, err = tx.Commit(ctx)
	expectCode(t, err, "bigip.call.irreversible")

	tx = transaction(t, device, "")
	if err := tx.Secret(probe, []string{"password"}, secret.SecretToken{Secret: "probe-v1"}); err != nil {
		t.Fatal(err)
	}
	if err := tx.AcceptIrreversible(); err != nil {
		t.Fatal(err)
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

// hold is a driver of the program that gives each request to the fixture, and
// holds each write until the test releases it. held gets a value at the first
// write.
type hold struct {
	lab     *native.FixtureDevice
	held    chan struct{}
	release chan struct{}
	first   sync.Once
	end     sync.Once
}

func holding(t *testing.T, lab *native.FixtureDevice) *hold {
	t.Helper()
	made := &hold{lab: lab, held: make(chan struct{}), release: make(chan struct{})}
	t.Cleanup(made.open)
	return made
}

func (h *hold) Send(ctx context.Context, request *native.Request) (*native.Response, error) {
	if request.Method != "GET" {
		h.first.Do(func() { close(h.held) })
		<-h.release
	}
	return h.lab.Send(ctx, request)
}

// open releases each write.
func (h *hold) open() { h.end.Do(func() { close(h.release) }) }

// heldTransaction is a transaction that sets the ratio of web1 through a held
// driver.
func heldTransaction(t *testing.T, requestID string, ratio int64) (*native.FixtureDevice, *hold, *native.Transaction) {
	t.Helper()
	lab := fixture(t)
	driver := holding(t, lab)
	_, device := open(t, native.Profiles{"east-a": native.REST(driver, false)}, native.Providers{})
	poolKey := key(t, device, "ltm/pool", pool)
	tx := transaction(t, device, requestID)
	setRatio(t, tx, poolKey, web1, ratio)
	return lab, driver, tx
}

// expectWaitEnded checks that the wait ended with the error of the context, and
// returns the run ID that the error names.
func expectWaitEnded(t *testing.T, err, cause error) string {
	t.Helper()
	var waited *native.WaitError
	if !errors.As(err, &waited) || !errors.Is(err, cause) {
		t.Fatalf("expected a wait that ended with %v, got %T %v", cause, err, err)
	}
	if bigip.Retryable(err) {
		t.Fatal("the end of a wait is retryable")
	}
	return waited.Run
}

// expectOneCommit releases the driver, then waits for the outcome of the run
// of the transaction, and checks that the fixture committed it one time.
func expectOneCommit(t *testing.T, lab *native.FixtureDevice, driver *hold, tx *native.Transaction, named string, want int64) {
	t.Helper()
	run, ok := tx.Run()
	if !ok {
		t.Fatal("no run after the wait ended")
	}
	defer run.Close()
	if named != run.ID() {
		t.Fatalf("the wait names run %q, the transaction %q", named, run.ID())
	}
	driver.open()
	outcome, err := run.Outcome(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() || ratio(t, lab, web1) != want || lab.Commits() != 1 {
		t.Fatalf("committed %v, ratio %d, commits %d", outcome.Committed(), ratio(t, lab, web1), lab.Commits())
	}
}

func TestACancelEndsAHeldWaitAtOnce(t *testing.T) {
	lab, driver, tx := heldTransaction(t, "cancelled", 4)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	cancelled := make(chan time.Time, 1)
	go func() {
		select {
		case <-driver.held:
			cancelled <- time.Now()
		case <-time.After(5 * time.Second):
			close(cancelled)
		}
		cancel()
	}()
	outcome, err := tx.Commit(ctx)
	returned := time.Now()
	if outcome != nil {
		t.Fatal("a cancelled wait gave an outcome")
	}
	named := expectWaitEnded(t, err, context.Canceled)
	at, ok := <-cancelled
	if !ok {
		t.Fatal("the driver got no write")
	}
	if waited := returned.Sub(at); waited > 100*time.Millisecond {
		t.Fatalf("the wait took %v after the cancel", waited)
	}
	expectOneCommit(t, lab, driver, tx, named, 4)
}

func TestACancelledContextSendsNothing(t *testing.T) {
	lab, _, tx := heldTransaction(t, "never", 3)
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	outcome, err := tx.Commit(ctx)
	if outcome != nil {
		t.Fatal("a cancelled context gave an outcome")
	}
	if named := expectWaitEnded(t, err, context.Canceled); named != "" {
		t.Fatalf("the wait names run %s", named)
	}
	time.Sleep(20 * time.Millisecond)
	if run, ok := tx.Run(); ok {
		_ = run.Close()
		t.Fatal("a cancelled context admitted a run")
	}
	if lab.Commits() != 0 || lab.Writes() != 0 || ratio(t, lab, web1) != 2 {
		t.Fatalf("commits %d, writes %d, ratio %d", lab.Commits(), lab.Writes(), ratio(t, lab, web1))
	}
	if _, err := native.Open(ctx, native.Profiles{"east-a": native.Fixture(lab)}, native.Providers{}); err != nil {
		expectWaitEnded(t, err, context.Canceled)
	} else {
		t.Fatal("a cancelled context opened an adaptor")
	}
}

func TestADeadlineEndsAHeldWaitAndNotTheRun(t *testing.T) {
	lab, driver, tx := heldTransaction(t, "late", 6)
	ctx, cancel := context.WithTimeout(context.Background(), 50*time.Millisecond)
	defer cancel()
	started := time.Now()
	outcome, err := tx.Commit(ctx)
	if outcome != nil {
		t.Fatal("a wait past its deadline gave an outcome")
	}
	named := expectWaitEnded(t, err, context.DeadlineExceeded)
	if waited := time.Since(started); waited > 500*time.Millisecond {
		t.Fatalf("the wait took %v", waited)
	}
	expectOneCommit(t, lab, driver, tx, named, 6)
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
		adaptor, err := native.Open(context.Background(), native.Profiles{"east-a": native.Fixture(lab)}, native.Providers{})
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
