// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"errors"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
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

// connection gives a connection, and closes it at the end of the test.
func connection(t *testing.T) func(*native.Connection, error) *native.Connection {
	return func(made *native.Connection, err error) *native.Connection {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { _ = made.Close() })
		return made
	}
}

// rest gives the REST driver over a connection.
func rest(t *testing.T) func(*native.Connection, error) native.Driver {
	return func(made *native.Connection, err error) native.Driver {
		t.Helper()
		return native.RestDriver{Connection: connection(t)(made, err)}
	}
}

func open(t *testing.T, drivers native.Drivers, providers native.Providers) (*native.Adaptor, *native.Device) {
	t.Helper()
	adaptor, err := native.Open(context.Background(), drivers, providers)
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
	return open(t, native.Drivers{"east-a": {rest(t)(native.Fixture(lab))}}, native.Providers{})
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
