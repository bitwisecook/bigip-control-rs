// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package adaptor_test

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"reflect"
	"strconv"
	"strings"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

const (
	secretSentinel = "sentinel-hunter2"
	secretMapText  = `
[sources.vault-prod]
kind = "vault"
address = "https://vault.shop.example:8200"
allow = [{ application = "checkout", locations = ["kv/shop/*"] }]

[secrets.checkout-probe]
source = "vault-prod"
secret = "kv/shop/probe#password"
version = "3"
`
)

func secretReason(t *testing.T, err error) secret.SecretReason {
	t.Helper()
	var failed *secret.SecretError
	if !errors.As(err, &failed) {
		t.Fatalf("expected a SecretError, got %v", err)
	}
	if strings.Contains(err.Error(), "sentinel") {
		t.Error("the error has the secret")
	}
	return failed.Reason
}

func answers(text string, err error) secret.SecretResolver {
	return secret.SecretResolverFunc(func(context.Context, secret.SecretLookup) ([]byte, error) { return []byte(text), err })
}

func TestSecretDriverIsNotShown(t *testing.T) {
	driver := transport.REST("bigip", "deploy", secretSentinel)
	driver.Secrets = secret.EnvSecretResolver{Prefix: "sentinel-prefix"}
	for _, format := range []string{"%v", "%+v", "%#v", "%s"} {
		text := fmt.Sprintf(format, []any{driver, &driver, adaptor.ObserveInput{Driver: driver}})
		if strings.Contains(text, "sentinel") || !strings.Contains(text, "deploy") {
			t.Errorf("%s: %s", format, text)
		}
	}
	if data, err := json.Marshal(driver); err != nil || strings.Contains(string(data), "sentinel") {
		t.Errorf("%s: %v", data, err)
	}
	// JSON of a value that holds a driver, as a log or a store writes it.
	passphrase := secretSentinel
	archive := transport.ReadDriver{Kind: "archive", Path: "x.ucs", Passphrase: &passphrase}
	pointer := &driver
	for _, holder := range []any{
		adaptor.ObserveInput{Driver: driver},
		estate.ConnectedEstateInput{Drivers: map[string]transport.ReadDriver{"east": driver, "store": archive}},
		adaptor.DeclaredInput{Driver: pointer},
		[]transport.ReadDriver{archive},
	} {
		if data, err := json.Marshal(holder); err != nil || strings.Contains(string(data), "sentinel") {
			t.Errorf("%T: %s: %v", holder, data, err)
		}
	}
	// Objects stay comparable with each resolver.
	driver.Secrets = answers("", nil)
	site := adaptor.New(bigip.Client{}, "east", driver)
	first, _ := site.Pool("/Common/pool")
	second, _ := site.Pool("/Common/pool")
	if first != second {
		t.Error("the same pool is different")
	}
}

// Any value that holds an adaptor or an estate keeps the password out of fmt,
// although fmt cannot call ReadDriver.String through a field that is not
// exported.
func TestHoldersOfADriverDoNotShowThePassword(t *testing.T) {
	driver := transport.REST("bigip", "deploy", secretSentinel)
	adaptor := adaptor.New((bigip.Client{}), "east", driver)
	virtual, _ := adaptor.VirtualServer("/Common/web")
	pool, _ := adaptor.Pool("/Common/pool")
	rule, _ := adaptor.Rule("/Common/rule")
	monitor, _ := adaptor.Monitor("/Common/tcp")
	dnsPool, _ := adaptor.DNSPool("/Common/dns")
	wideIP, _ := adaptor.WideIP("/Common/www.example")
	route, _ := adaptor.Route("/mgmt/tm/ltm/pool")
	connected := estate.ConnectedEstateInput{Drivers: map[string]transport.ReadDriver{"east": driver}}
	writer := adaptor.TmshWriter()
	estate, pointerEstate := estate.New((bigip.Client{}), connected), estate.New((bigip.Client{}), &connected)
	holders := []any{
		adaptor, virtual, pool, rule, monitor, dnsPool, wideIP, route, writer, estate, pointerEstate,
		&adaptor, &virtual, &pool, &rule, &monitor, &dnsPool, &wideIP, &route, &writer, &estate,
	}
	for _, holder := range holders {
		for _, format := range []string{"%v", "%+v", "%#v", "%s"} {
			if text := fmt.Sprintf(format, holder); strings.Contains(text, "sentinel") {
				t.Errorf("%T %s: %s", holder, format, text)
			}
		}
	}
	// The same adaptor gives equal objects.
	if again, _ := adaptor.Pool("/Common/pool"); again != pool {
		t.Error("the same pool is different")
	}
}

// secretDevice is a device with one monitor. If a request changes the monitor,
// the device shows the password as shown, or refuses the change if status is
// not zero.
type secretDevice struct {
	shown   string
	status  int
	changes []string
	monitor map[string]string
}

func (device *secretDevice) ServeHTTP(writer http.ResponseWriter, request *http.Request) {
	answer := func(status int, body any) {
		writer.Header().Set("Content-Type", "application/json")
		writer.WriteHeader(status)
		_ = json.NewEncoder(writer).Encode(body)
	}
	switch request.URL.Path {
	case "/mgmt/tm/sys/version":
		_, _ = io.WriteString(writer, `{"entries": {"version": {"nestedStats": {"entries": {
			"Version": {"description": "21.1.0.1"}, "Build": {"description": "0.0.26"}}}}}}`)
	case "/mgmt/tm/cm/device":
		_, _ = io.WriteString(writer, `{"items": [{"selfDevice": true, "machineId": "lab"}]}`)
	case "/mgmt/tm/ltm/monitor/http/~Common~probe":
		if request.Method == http.MethodPatch {
			body, _ := io.ReadAll(request.Body)
			device.changes = append(device.changes, string(body))
			if device.status != 0 {
				answer(device.status, map[string]any{"code": device.status, "message": string(body)})
				return
			}
			device.monitor["password"] = device.shown
		}
		answer(http.StatusOK, device.monitor)
	default:
		answer(http.StatusNotFound, map[string]any{
			"code": 404, "apiError": 3, "message": "01020036:3: The requested Monitor (/Common/absent) was not found."})
	}
}

func TestSecretWrite(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to write a secret")
	}
	// The fixture on this host has a certificate that nobody signed.
	t.Setenv("BIGIP_REST_TEST_INSECURE", "1")
	text := secretSentinel + ` "\ é <&>`
	probe := secret.SecretToken{Secret: "checkout-probe"}
	write := func(device *secretDevice, secrets secret.SecretResolver, path, field string) (secret.SecretState, error) {
		device.monitor = map[string]string{
			"kind": "tm:ltm:monitor:http:httpstate", "name": "probe", "fullPath": "/Common/probe"}
		server := httptest.NewTLSServer(device)
		defer server.Close()
		port, err := strconv.ParseUint(server.URL[strings.LastIndex(server.URL, ":")+1:], 10, 16)
		if err != nil {
			t.Fatal(err)
		}
		driver, verify := transport.REST("127.0.0.1", "writer", "fixture"), false
		driver.Port, driver.VerifyTLS, driver.Secrets = uint16(port), &verify, secrets
		return adaptor.New((bigip.Client{Executable: bridge}), "east", driver).
			WriteSecret(context.Background(), "ltm monitor http", path, field, probe)
	}

	for shown, expected := range map[string]secret.SecretState{"$M$ab$sealed": secret.SecretEncrypted, "": secret.SecretNotShown} {
		device, given := &secretDevice{shown: shown}, []byte(text)
		state, err := write(device, secret.SecretResolverFunc(func(_ context.Context, lookup secret.SecretLookup) ([]byte, error) {
			if !reflect.DeepEqual(lookup, secret.SecretLookup{Location: "checkout-probe"}) {
				t.Errorf("unexpected lookup %+v", lookup)
			}
			return given, nil
		}), "/Common/probe", "password")
		if err != nil || state != expected || len(device.changes) != 1 {
			t.Fatalf("%q: %q %v, %d changes", shown, state, err, len(device.changes))
		}
		var change map[string]string
		if err := json.Unmarshal([]byte(device.changes[0]), &change); err != nil || change["password"] != text {
			t.Errorf("the device got a different value: %v", err)
		}
		if bytes.ContainsFunc(given, func(r rune) bool { return r != 0 }) {
			t.Error("the value is still there")
		}
	}

	for _, test := range []struct {
		device  secretDevice
		secrets secret.SecretResolver
		path    string
		reason  secret.SecretReason
		changes int
	}{
		{reason: secret.SecretNoResolver},
		{secrets: answers("", secret.ErrSecretNotFound), reason: secret.SecretNotFound},
		{secrets: answers("", errors.New(secretSentinel)), reason: secret.SecretResolverFailed},
		{secrets: answers(text, nil), path: "/Common/absent", reason: secret.SecretNotWritten},
		{device: secretDevice{status: 400}, secrets: answers(text, nil), reason: secret.SecretRefused, changes: 1},
		{device: secretDevice{shown: text}, secrets: answers(text, nil), reason: secret.SecretNotEncrypted, changes: 1},
	} {
		path := test.path
		if path == "" {
			path = "/Common/probe"
		}
		state, err := write(&test.device, test.secrets, path, "password")
		if secretReason(t, err) != test.reason || state != "" || len(test.device.changes) != test.changes {
			t.Errorf("%s: %q %v, %d changes", test.reason, state, err, len(test.device.changes))
		}
	}

	var rejected *bigip.APIError
	var failed *secret.SecretError
	_, err := write(&secretDevice{}, answers(text, nil), "/Common/probe", "description")
	if !errors.As(err, &rejected) || errors.As(err, &failed) || strings.Contains(err.Error(), secretSentinel) {
		t.Errorf("a field that is not for a secret gave %v", err)
	}
	archive := transport.Archive("../../../fixtures/estate/checkout.scf", transport.SCF)
	archive.Secrets = answers(text, nil)
	_, err = adaptor.New((bigip.Client{Executable: bridge}), "east", archive).
		WriteSecret(context.Background(), "ltm monitor http", "/Common/probe", "password", probe)
	if err == nil || errors.As(err, &failed) {
		t.Errorf("an archive gave %v", err)
	}
}
