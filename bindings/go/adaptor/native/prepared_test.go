// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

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
	if stopped.State != "stopped" || stopped.Cause == nil || ratio(t, lab, web1) != 7 || lab.Locks() != 0 {
		t.Fatalf("after stop: status %+v, ratio %d, locks %d", stopped, ratio(t, lab, web1), lab.Locks())
	}
	if prepared.Close() != nil || prepared.Run() != nil || prepared.Preview() != nil {
		t.Fatal("a closed prepared transaction gave its run or its preview")
	}
	expectCode(t, func() error { _, err := prepared.Commit(ctx); return err }(), "bigip.go.closed")
}
