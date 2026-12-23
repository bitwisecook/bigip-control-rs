// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"runtime"
	"strings"
	"sync/atomic"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// forward is an exchange of the program: it gives each request to the fixture.
func forward(lab *native.FixtureDevice, calls *atomic.Int64) transport.Exchange {
	return transport.ExchangeFunc(func(ctx context.Context, request *transport.Request) (*transport.Response, error) {
		calls.Add(1)
		return lab.Send(ctx, request)
	})
}

func TestAnExchangeOfTheProgramCarriesASecret(t *testing.T) {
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
	_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(forward(lab, &calls), true))}},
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

func TestAnExchangeThatPanicsSettlesOneTime(t *testing.T) {
	for name, fail := range map[string]func(){
		"panic":  func() { panic("a fault in the driver") },
		"Goexit": runtime.Goexit,
	} {
		t.Run(name, func(t *testing.T) {
			lab := fixture(t)
			var calls atomic.Int64
			exchange := transport.ExchangeFunc(func(context.Context, *transport.Request) (*transport.Response, error) {
				calls.Add(1)
				fail()
				return nil, nil
			})
			_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(exchange, false))}}, native.Providers{})
			poolKey := key(t, device, "ltm/pool", pool)
			before := native.Settlements()
			_, err := device.Load(context.Background(), native.LoadOptions{Keys: []native.Key{poolKey}})
			if err == nil {
				t.Fatal("a load through an exchange that fails succeeded")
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

func TestANativePartitionDenialIsNeitherUnauthenticatedNorRetryable(t *testing.T) {
	lab := fixture(t)
	var deniedReads atomic.Int64
	exchange := transport.ExchangeFunc(func(ctx context.Context, request *transport.Request) (*transport.Response, error) {
		if request.Method == "GET" && strings.Contains(request.Target, "/mgmt/tm/ltm/pool/~P~checkout") {
			deniedReads.Add(1)
			return &transport.Response{Status: 401, Body: []byte(`{"code":401,"message":"01020066:3: User doesn't have access to /P/checkout","apiError":1}`)}, nil
		}
		return lab.Send(ctx, request)
	})
	_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(exchange, false))}}, native.Providers{})
	poolKey := key(t, device, "ltm/pool", pool)
	_, err := device.Load(context.Background(), native.LoadOptions{Keys: []native.Key{poolKey}})
	problem := expectCode(t, err, "bigip.rest.401")
	if !errors.Is(err, bigip.ErrDenied) || errors.Is(err, bigip.ErrUnauthenticated) || bigip.Retryable(err) {
		t.Fatalf("partition denial classified as %s, retryable=%t", problem.Class, bigip.Retryable(err))
	}
	if problem.NativeStatus != 401 || problem.Delivery != "answered" || deniedReads.Load() != 1 {
		t.Fatalf("status=%d, delivery=%q, denied reads=%d", problem.NativeStatus, problem.Delivery, deniedReads.Load())
	}
	var record struct {
		Native struct {
			MessageID string `json:"message_id"`
		} `json:"native"`
	}
	if err := json.Unmarshal(problem.Record, &record); err != nil || record.Native.MessageID != "01020066" {
		t.Fatalf("native message ID=%q, decode error=%v", record.Native.MessageID, err)
	}
}

func TestTheInputsOfAnIAppGiveAWarning(t *testing.T) {
	// A device with no iApp service, and a folder for it.
	exchange := transport.ExchangeFunc(func(_ context.Context, request *transport.Request) (*transport.Response, error) {
		status := http.StatusOK
		if strings.Contains(request.Target, "/application/service/") {
			status = http.StatusNotFound
		}
		header := http.Header{"Content-Type": {"application/json"}}
		return &transport.Response{Status: status, Header: header, Body: []byte(`{"fullPath":"/P"}`)}, nil
	})
	_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(exchange, true))}}, native.Providers{})
	inputs := secret.SecretToken{Secret: "inputs", Version: "v1"}
	tx, err := device.IAppCreation("/P/shop", "/P/web", 5, inputs, "payments", "")
	if err != nil {
		t.Fatal(err)
	}
	defer tx.Close()
	if err := tx.Load(context.Background()); err != nil {
		t.Fatal(err)
	}
	preview, err := tx.Preview()
	if err != nil {
		t.Fatal(err)
	}
	warnings := preview.Warnings()
	if len(warnings) != 1 {
		t.Fatalf("the warnings are %v", warnings)
	}
	// No lab record permits an iApp service, so the preview is not ready.
	blockers := preview.Blockers()
	if preview.Ready() || len(blockers) != 1 {
		t.Fatalf("ready is %v, and the blockers are %v", preview.Ready(), blockers)
	}
	expectCode(t, blockers[0], "bigip.qualify.capability")
	if !strings.Contains(warnings[0].Error(), "a double quote or a backslash") {
		t.Fatalf("the warning does not say what to check: %v", warnings[0])
	}
}
