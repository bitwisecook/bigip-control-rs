// SPDX-License-Identifier: MIT

//go:build cgo

package bigip

import (
	"context"
	"errors"
	"testing"
)

func TestClientInvokesNativeProtocol(t *testing.T) {
	var policy struct{ Mode string }
	if err := (Client{}).Invoke(context.Background(), "monitor_policy", "/Common/tcp", &policy); err != nil {
		t.Fatal(err)
	}
	if policy.Mode == "" {
		t.Fatal("the native library returned no monitor policy mode")
	}
	var rejected *APIError
	err := (Client{}).Invoke(context.Background(), "no_such_operation", nil, &policy)
	if !errors.As(err, &rejected) || rejected.Code == "" {
		t.Fatalf("want native APIError, got %v", err)
	}
}

func TestClientChecksContext(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if err := (Client{}).Invoke(ctx, "monitor_policy", "/Common/tcp", nil); !errors.Is(err, context.Canceled) {
		t.Fatalf("want a cancelled context, got %v", err)
	}
}
