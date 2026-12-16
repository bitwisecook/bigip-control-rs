// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"strings"
	"testing"
)

type unusedTransport struct{ password []string }

func (unusedTransport) RoundTrip(*http.Request) (*http.Response, error) {
	return nil, errors.New("the library must not send a request")
}

func TestTransportNeedsTheNativeLibrary(t *testing.T) {
	ctx := context.Background()
	driver := RESTOver("bigip.example", unusedTransport{[]string{"sentinel-hunter2"}})
	driver.Secrets = SecretResolverFunc(func(context.Context, SecretLookup) ([]byte, error) { return []byte("value"), nil })
	adaptor := Client{Executable: "must-not-start"}.Adaptor("east", driver)
	if adaptor != adaptor { // a transport that is not comparable does not cause a panic
		t.Fatal("an adaptor is not equal to itself")
	}
	if text := fmt.Sprintf("%v %+v %#v %+v", driver, driver, driver, adaptor); strings.Contains(text, "sentinel") {
		t.Fatalf("the driver shows its transport: %s", text)
	}
	pool, _ := adaptor.Pool("/Common/web")
	_, observed := pool.Members(ctx)
	_, written := adaptor.WriteSecret(ctx, "ltm monitor http", "/Common/probe", "password", SecretToken{Secret: "probe"})
	for _, err := range []error{observed, written} {
		if err == nil || !strings.Contains(err.Error(), "requires cgo, and an import of") {
			t.Errorf("expected the necessary import, got %v", err)
		}
	}

	_, err := Client{Executable: "must-not-start"}.PreviewEstateWithDrivers(ctx, ConnectedEstateInput{
		Drivers: map[string]ReadDriver{"east": driver},
	})
	if err == nil || !strings.Contains(err.Error(), "needs a driver without a Transport") {
		t.Errorf("an estate accepted a transport: %v", err)
	}
	if _, err := TMSHOverREST(driver); err == nil {
		t.Error("tmsh over HTTPS accepted a transport")
	}
	driver.Tmsh = true
	if _, err := (Client{}).Adaptor("east", driver).SampleConnections(ctx, 443); err == nil ||
		!strings.Contains(err.Error(), "native REST driver") {
		t.Errorf("tmsh accepted a transport: %v", err)
	}
}

func TestTransportBaseURL(t *testing.T) {
	for want, driver := range map[string]ReadDriver{
		"https://bigip.example":      {Host: "bigip.example"},
		"https://bigip.example:8443": {Host: "bigip.example", Port: 8443},
		"https://[2001:db8::1]":      {Host: "2001:db8::1"},
		"https://[2001:db8::1]:8443": {Host: "[2001:db8::1]", Port: 8443},
		"https://192.0.2.1:443":      {Host: "192.0.2.1", Port: 443},
	} {
		if got := driver.baseURL(); got != want {
			t.Errorf("got %s, want %s", got, want)
		}
	}
}
