// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"errors"
	"runtime"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func TestAFinaliserFreesAForgottenHandle(t *testing.T) {
	lab := fixture(t)
	func() {
		adaptor, err := native.Open(context.Background(), native.Drivers{"east-a": {rest(t)(native.Fixture(lab))}}, native.Providers{})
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
