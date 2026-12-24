// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"errors"
	"sync"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// again is an exchange that runs hook one time, before the first request that
// comes after the test sets it.
type again struct {
	lab  *native.FixtureDevice
	mu   sync.Mutex
	hook func()
}

func (a *again) set(hook func()) {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.hook = hook
}

func (a *again) Send(ctx context.Context, request *transport.Request) (*transport.Response, error) {
	a.mu.Lock()
	hook := a.hook
	a.hook = nil
	a.mu.Unlock()
	if hook != nil {
		hook()
	}
	return a.lab.Send(ctx, request)
}

func TestAnExchangeCanLoadFromTheDeviceThatCallsIt(t *testing.T) {
	driver := &again{lab: fixture(t)}
	_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(driver, false))}}, native.Providers{})
	keys := []native.Key{key(t, device, "ltm/pool", pool)}
	nested := errors.New("the exchange did not load")
	driver.set(func() { _, nested = device.Load(context.Background(), native.LoadOptions{Keys: keys}) })
	if _, err := device.Load(context.Background(), native.LoadOptions{Keys: keys}); err != nil || nested != nil {
		t.Fatalf("load: %v, load from the exchange: %v", err, nested)
	}
}

func TestACallEndsAfterTheProgramClosesTheDevice(t *testing.T) {
	driver := &again{lab: fixture(t)}
	adaptor, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(driver, false))}}, native.Providers{})
	keys := []native.Key{key(t, device, "ltm/pool", pool)}
	driver.set(func() { _, _ = device.Close(), adaptor.Close() })
	if _, err := device.Load(context.Background(), native.LoadOptions{Keys: keys}); err != nil {
		t.Fatalf("the load that was in progress: %v", err)
	}
	_, err := device.Load(context.Background(), native.LoadOptions{Keys: keys})
	expectCode(t, err, "bigip.go.closed")
}
