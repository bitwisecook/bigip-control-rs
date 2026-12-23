// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

import (
	"errors"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/tmsh"
)

func TestAnUnknownFailureOfAChangeIsInDoubt(t *testing.T) {
	for _, test := range []struct {
		handed   bool
		err      error
		delivery tmsh.TmshDelivery
	}{
		{true, errors.New("a reply that does not decode"), tmsh.TmshMaybeDelivered},
		{true, &bigip.Error{Code: "bigip.c.panic"}, tmsh.TmshMaybeDelivered},
		{true, &bigip.Error{Code: "bigip.c.panic", Delivery: "maybe-delivered"}, tmsh.TmshMaybeDelivered},
		{true, &bigip.Error{Code: "bigip.protocol.invalid-request", Delivery: "not-sent"}, tmsh.TmshNotSent},
		{true, &bigip.Error{Delivery: "answered"}, tmsh.TmshAnswered},
		{false, errors.New("a value that does not encode"), tmsh.TmshNotSent},
	} {
		var failure *tmsh.TmshError
		if err := tmshFailure(test.handed, test.err); !errors.As(err, &failure) || failure.Delivery != test.delivery {
			t.Errorf("%v: expected %s, got %v", test.err, test.delivery, err)
		}
	}
}
