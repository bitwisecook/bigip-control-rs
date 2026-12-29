// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"fmt"
	"os"
	"runtime"
	"testing"
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// silent is an exchange, a resolver and a credentials function of the program.
type silent struct{ name string }

func (*silent) Send(context.Context, *transport.Request) (*transport.Response, error) {
	return &transport.Response{Status: 500}, nil
}

func (*silent) Resolve(context.Context, secret.SecretLookup) ([]byte, error) {
	return nil, secret.ErrSecretNotFound
}

func (*silent) password(context.Context, string, string) ([]byte, error) { return nil, nil }

// openRefused opens an adaptor whose exchange, resolver or credentials function
// the library refuses. Each object sends its name to freed when nothing holds it.
func openRefused(freed chan<- string) error {
	watched := func(name string) *silent {
		object := &silent{name: name}
		runtime.SetFinalizer(object, func(object *silent) { freed <- object.name })
		return object
	}
	exchange, resolver, credentials := watched("exchange"), watched("resolver"), watched("credentials")
	connection, err := native.Exchange(exchange, false)
	if err != nil {
		return err
	}
	defer connection.Close()
	adaptor, err := native.Open(context.Background(), native.Drivers{"east-a": {native.RestDriver{Connection: connection}}},
		native.Providers{Secrets: resolver, Credentials: credentials.password})
	if err == nil {
		adaptor.Close()
	}
	return err
}

// bindings/tests/test_refused_registration.py runs this test, with the library
// of refusing_library.py.
func TestARefusedRegistrationReleasesTheCallback(t *testing.T) {
	if os.Getenv("BIGIP_TEST_REFUSE") == "" {
		t.Skip("needs the library that refuses a registration")
	}
	freed := make(chan string, 3)
	if err := openRefused(freed); err == nil {
		t.Fatal("the library did not refuse the registration")
	}
	seen := map[string]bool{}
	for deadline := time.Now().Add(10 * time.Second); len(seen) < 3; {
		runtime.GC()
		select {
		case name := <-freed:
			seen[name] = true
		case <-time.After(10 * time.Millisecond):
			if time.Now().After(deadline) {
				t.Fatalf("something still holds a callback; released: %v", seen)
			}
		}
	}
	fmt.Println("released")
}
