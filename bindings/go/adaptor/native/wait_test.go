// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"errors"
	"sync"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// hold is an exchange of the program that gives each request to the fixture, and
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

func (h *hold) Send(ctx context.Context, request *transport.Request) (*transport.Response, error) {
	if request.Method != "GET" {
		h.first.Do(func() { close(h.held) })
		<-h.release
	}
	return h.lab.Send(ctx, request)
}

// open releases each write.
func (h *hold) open() { h.end.Do(func() { close(h.release) }) }

// heldTransaction is a transaction that sets the ratio of web1 through a held
// exchange.
func heldTransaction(t *testing.T, requestID string, ratio int64) (*native.FixtureDevice, *hold, *native.Transaction) {
	t.Helper()
	lab := fixture(t)
	driver := holding(t, lab)
	_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(driver, false))}}, native.Providers{})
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
	if _, err := native.Open(ctx, native.Drivers{"east-a": {rest(t)(native.Fixture(lab))}}, native.Providers{}); err != nil {
		expectWaitEnded(t, err, context.Canceled)
	} else {
		t.Fatal("a cancelled context opened an adaptor")
	}
}

func TestADeadlineEndsAHeldWaitAndNotTheRun(t *testing.T) {
	lab, driver, tx := heldTransaction(t, "late", 6)
	// The deadline passes after the admission, while the exchange holds the write.
	if err := tx.Load(context.Background()); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 300*time.Millisecond)
	defer cancel()
	started := time.Now()
	outcome, err := tx.Commit(ctx)
	if outcome != nil {
		t.Fatal("a wait past its deadline gave an outcome")
	}
	named := expectWaitEnded(t, err, context.DeadlineExceeded)
	if waited := time.Since(started); waited > 2*time.Second {
		t.Fatalf("the wait took %v", waited)
	}
	expectOneCommit(t, lab, driver, tx, named, 6)
}
