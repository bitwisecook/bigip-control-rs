// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package transport_test

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"strings"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

type unusedTransport struct{ password []string }

func (unusedTransport) RoundTrip(*http.Request) (*http.Response, error) {
	return nil, errors.New("the library must not send a request")
}

func TestTransportNeedsTheNativeLibrary(t *testing.T) {
	ctx := context.Background()
	driver := transport.RESTOver("bigip.example", unusedTransport{[]string{"sentinel-hunter2"}})
	driver.Secrets = secret.SecretResolverFunc(func(context.Context, secret.SecretLookup) ([]byte, error) { return []byte("value"), nil })
	site := adaptor.New(bigip.Client{Executable: "must-not-start"}, "east", driver)
	if site != site { // a transport that is not comparable does not cause a panic
		t.Fatal("an adaptor is not equal to itself")
	}
	if text := fmt.Sprintf("%v %+v %#v %+v", driver, driver, driver, site); strings.Contains(text, "sentinel") {
		t.Fatalf("the driver shows its transport: %s", text)
	}
	pool, _ := site.Pool("/Common/web")
	_, observed := pool.Members(ctx)
	_, written := site.WriteSecret(ctx, "ltm monitor http", "/Common/probe", "password", secret.SecretToken{Secret: "probe"})
	for _, err := range []error{observed, written} {
		if err == nil || !strings.Contains(err.Error(), "requires cgo, and an import of") {
			t.Errorf("expected the necessary import, got %v", err)
		}
	}

	_, err := estate.PreviewEstateWithDrivers(ctx, bigip.Client{Executable: "must-not-start"}, estate.ConnectedEstateInput{
		Drivers: map[string]transport.ReadDriver{"east": driver},
	})
	if err == nil || !strings.Contains(err.Error(), "needs a driver without a Transport") {
		t.Errorf("an estate accepted a transport: %v", err)
	}
	if _, err := transport.TMSHOverREST(driver); err == nil {
		t.Error("tmsh over HTTPS accepted a transport")
	}
	driver.Tmsh = true
	if _, err := adaptor.New((bigip.Client{}), "east", driver).SampleConnections(ctx, 443); err == nil ||
		!strings.Contains(err.Error(), "native REST driver") {
		t.Errorf("tmsh accepted a transport: %v", err)
	}
}
