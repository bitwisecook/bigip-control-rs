// SPDX-License-Identifier: MIT

package bigip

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
	"slices"
	"strconv"
	"strings"
	"testing"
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

func TestSecretValueIsHidden(t *testing.T) {
	data := []byte(secretSentinel)
	value := newSecretValue(data)
	holder := struct {
		Shown  SecretValue
		hidden SecretValue
	}{value, value}
	number := fmt.Sprint([]byte(secretSentinel)[:4])
	for _, format := range []string{"%v", "%+v", "%#v", "%s", "%q", "%x", "%d"} {
		for _, item := range []any{value, &value, holder, []SecretValue{value}} {
			text := fmt.Sprintf(format, item)
			if strings.Contains(text, secretSentinel) || strings.Contains(text, strings.Trim(number, "[]")) ||
				strings.Contains(text, fmt.Sprintf("%x", secretSentinel)) {
				t.Errorf("%s shows the secret: %s", format, text)
			}
		}
	}
	if _, err := json.Marshal(holder); err == nil {
		t.Error("a secret became JSON")
	}
	value.Clear()
	if value.Bytes() != nil || bytes.ContainsFunc(data, func(r rune) bool { return r != 0 }) {
		t.Error("the secret is still there")
	}
	SecretValue{}.Clear()
}

func TestSecretTokenText(t *testing.T) {
	token := SecretToken{Secret: "kv/shop/probe", Source: "vault-prod", Version: "12"}
	if text := token.String(); text != "kv/shop/probe in vault-prod version 12" {
		t.Error(text)
	}
	data, err := json.Marshal(SecretToken{Secret: "checkout-probe"})
	if err != nil || string(data) != `{"secret":"checkout-probe"}` {
		t.Errorf("%s: %v", data, err)
	}
}

func secretReason(t *testing.T, err error) SecretReason {
	t.Helper()
	var failed *SecretError
	if !errors.As(err, &failed) {
		t.Fatalf("expected a SecretError, got %v", err)
	}
	if strings.Contains(err.Error(), "sentinel") {
		t.Error("the error has the secret")
	}
	return failed.Reason
}

func answers(text string, err error) SecretResolver {
	return SecretResolverFunc(func(context.Context, SecretLookup) ([]byte, error) { return []byte(text), err })
}

// askDriver gets a value as WriteSecret does.
func askDriver(ctx context.Context, resolver SecretResolver, token SecretToken) (SecretValue, error) {
	return askResolver(ctx, resolver, SecretLookup{Location: token.Secret, Source: token.Source, Version: token.Version}, token)
}

// secretFixtures has the cases that each language must pass.
type secretFixtures struct {
	Environment map[string]string
	DotEnv      map[string]*string `json:"example.env"`
	KeyValue    map[string]*string `json:"example.properties"`
	Failures    map[string]string
	Arguments   struct {
		Given    []string
		Expected map[string]*string
		Refused  [][]string
	}
}

const secretFiles = "../../fixtures/secrets/"

func readSecretFixtures(t *testing.T) secretFixtures {
	t.Helper()
	data, err := os.ReadFile(secretFiles + "expected.json")
	if err != nil {
		t.Fatal(err)
	}
	var fixtures secretFixtures
	if err := json.Unmarshal(data, &fixtures); err != nil {
		t.Fatal(err)
	}
	if len(fixtures.DotEnv) == 0 || len(fixtures.KeyValue) == 0 || len(fixtures.Arguments.Refused) == 0 {
		t.Fatal("the fixtures have no cases")
	}
	return fixtures
}

func checkSecrets(t *testing.T, resolver SecretResolver, expected map[string]*string) {
	t.Helper()
	for location, want := range expected {
		value, err := resolver.Resolve(context.Background(), SecretLookup{Location: location})
		if want == nil {
			if !errors.Is(err, ErrSecretNotFound) {
				t.Errorf("%s: %q %v", location, value, err)
			}
		} else if err != nil || value == nil || string(value) != *want {
			t.Errorf("%s: %q %v, expected %q", location, value, err, *want)
		}
	}
	_, err := resolver.Resolve(context.Background(), SecretLookup{Location: "absent", Version: "2"})
	if err == nil || errors.Is(err, ErrSecretNotFound) {
		t.Errorf("a token with a version gave %v", err)
	}
}

func TestSecretFiles(t *testing.T) {
	fixtures := readSecretFixtures(t)
	checkSecrets(t, DotEnvSecretResolver{Path: secretFiles + "example.env"}, fixtures.DotEnv)
	checkSecrets(t, KeyValueSecretResolver{secretFiles + "example.properties"}, fixtures.KeyValue)
	path := "sentinel-path"
	checkSecrets(t, DotEnvSecretResolver{secretFiles + "example.env", "KV_"}, map[string]*string{"shop-api-key": &path})

	for name, place := range fixtures.Failures {
		var resolver SecretResolver = KeyValueSecretResolver{secretFiles + name}
		if strings.HasSuffix(name, ".env") {
			resolver = DotEnvSecretResolver{Path: secretFiles + name}
		}
		_, err := resolver.Resolve(context.Background(), SecretLookup{Location: "good"})
		if err == nil || !strings.HasPrefix(err.Error(), place) || strings.Contains(err.Error(), "sentinel") {
			t.Errorf("%s: %v", name, err)
		}
	}
	_, err := KeyValueSecretResolver{secretFiles + "absent"}.Resolve(context.Background(), SecretLookup{Location: "good"})
	if !errors.Is(err, os.ErrNotExist) || errors.Is(err, ErrSecretNotFound) {
		t.Errorf("an absent file gave %v", err)
	}
}

func TestSecretEnvironment(t *testing.T) {
	text, prefixed := secretSentinel, "prefixed"
	for location, variable := range readSecretFixtures(t).Environment {
		t.Setenv(variable, text)
		t.Setenv("BIGIP_"+variable, prefixed)
		checkSecrets(t, EnvSecretResolver{}, map[string]*string{location: &text, "absent/secret": nil})
		checkSecrets(t, EnvSecretResolver{"BIGIP_"}, map[string]*string{location: &prefixed})
	}
}

func TestSecretArguments(t *testing.T) {
	arguments := readSecretFixtures(t).Arguments
	resolver, err := NewArgumentSecretResolver(arguments.Given)
	if err != nil {
		t.Fatal(err)
	}
	checkSecrets(t, resolver, arguments.Expected)
	checkSecrets(t, ArgumentSecretResolver{}, map[string]*string{"absent": nil})
	for _, format := range []string{"%v", "%+v", "%#v", "%s"} {
		if text := fmt.Sprintf(format, resolver); strings.Contains(text, "sentinel") {
			t.Errorf("%s shows the secret: %s", format, text)
		}
	}
	for _, refused := range arguments.Refused {
		if _, err := NewArgumentSecretResolver(refused); err == nil || strings.Contains(err.Error(), "sentinel") {
			t.Errorf("%q gave %v", refused, err)
		}
	}
}

func TestSecretChain(t *testing.T) {
	last, equals := "last", "sentinel=one=two"
	chain := ChainSecretResolver{KeyValueSecretResolver{secretFiles + "example.properties"}, answers(last, nil)}
	for location, want := range map[string]string{"equals": equals, "absent": last} {
		value, err := chain.Resolve(context.Background(), SecretLookup{Location: location})
		if err != nil || string(value) != want {
			t.Errorf("%s: %q %v", location, value, err)
		}
	}
	broken := ChainSecretResolver{KeyValueSecretResolver{secretFiles + "no-name.properties"}, answers(last, nil)}
	_, err := askDriver(context.Background(), broken, SecretToken{Secret: "absent"})
	if secretReason(t, err) != SecretResolverFailed {
		t.Error(err)
	}
	_, err = askDriver(context.Background(), ChainSecretResolver{}, SecretToken{Secret: "absent"})
	if secretReason(t, err) != SecretNotFound || !errors.Is(err, ErrSecretNotFound) {
		t.Error(err)
	}
}

func TestSecretDriverIsNotShown(t *testing.T) {
	driver := REST("bigip", "deploy", secretSentinel)
	driver.Secrets = EnvSecretResolver{"sentinel-prefix"}
	for _, format := range []string{"%v", "%+v", "%#v", "%s"} {
		text := fmt.Sprintf(format, []any{driver, &driver, ObserveInput{Driver: driver}})
		if strings.Contains(text, "sentinel") || !strings.Contains(text, "deploy") {
			t.Errorf("%s: %s", format, text)
		}
	}
	if data, err := json.Marshal(driver); err != nil || strings.Contains(string(data), "sentinel") {
		t.Errorf("%s: %v", data, err)
	}
	// JSON of a value that holds a driver, as a log or a store writes it.
	passphrase := secretSentinel
	archive := ReadDriver{Kind: "archive", Path: "x.ucs", Passphrase: &passphrase}
	pointer := &driver
	for _, holder := range []any{
		ObserveInput{Driver: driver},
		ConnectedEstateInput{Drivers: map[string]ReadDriver{"east": driver, "store": archive}},
		declaredInput{Driver: pointer},
		[]ReadDriver{archive},
	} {
		if data, err := json.Marshal(holder); err != nil || strings.Contains(string(data), "sentinel") {
			t.Errorf("%T: %s: %v", holder, data, err)
		}
	}
	// Only the request to the library holds them.
	request, err := encodeRequest("check", ConnectedEstateInput{
		Drivers: map[string]ReadDriver{"east": driver, "store": archive},
	})
	if err != nil {
		t.Fatal(err)
	}
	var decoded struct {
		Input ConnectedEstateInput `json:"input"`
	}
	if err := json.Unmarshal(request, &decoded); err != nil ||
		decoded.Input.Drivers["east"].Password != secretSentinel ||
		*decoded.Input.Drivers["store"].Passphrase != secretSentinel {
		t.Errorf("the request lost a credential: %v", err)
	}
	// Objects stay comparable with each resolver.
	driver.Secrets = answers("", nil)
	adaptor := (Client{}).Adaptor("east", driver)
	first, _ := adaptor.Pool("/Common/pool")
	second, _ := adaptor.Pool("/Common/pool")
	if first != second {
		t.Error("the same pool is different")
	}
}

// Any value that holds an adaptor or an estate keeps the password out of fmt,
// although fmt cannot call ReadDriver.String through a field that is not
// exported.
func TestHoldersOfADriverDoNotShowThePassword(t *testing.T) {
	driver := REST("bigip", "deploy", secretSentinel)
	adaptor := (Client{}).Adaptor("east", driver)
	virtual, _ := adaptor.VirtualServer("/Common/web")
	pool, _ := adaptor.Pool("/Common/pool")
	rule, _ := adaptor.Rule("/Common/rule")
	monitor, _ := adaptor.Monitor("/Common/tcp")
	dnsPool, _ := adaptor.DNSPool("/Common/dns")
	wideIP, _ := adaptor.WideIP("/Common/www.example")
	route, _ := adaptor.Route("/mgmt/tm/ltm/pool")
	connected := ConnectedEstateInput{Drivers: map[string]ReadDriver{"east": driver}}
	writer := adaptor.TmshWriter()
	estate, pointerEstate := (Client{}).Estate(connected), (Client{}).Estate(&connected)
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
	probe := SecretToken{Secret: "checkout-probe"}
	write := func(device *secretDevice, secrets SecretResolver, path, field string) (SecretState, error) {
		device.monitor = map[string]string{
			"kind": "tm:ltm:monitor:http:httpstate", "name": "probe", "fullPath": "/Common/probe"}
		server := httptest.NewTLSServer(device)
		defer server.Close()
		port, err := strconv.ParseUint(server.URL[strings.LastIndex(server.URL, ":")+1:], 10, 16)
		if err != nil {
			t.Fatal(err)
		}
		driver, verify := REST("127.0.0.1", "writer", "fixture"), false
		driver.Port, driver.VerifyTLS, driver.Secrets = uint16(port), &verify, secrets
		return (Client{Executable: bridge}).Adaptor("east", driver).
			WriteSecret(context.Background(), "ltm monitor http", path, field, probe)
	}

	for shown, expected := range map[string]SecretState{"$M$ab$sealed": SecretEncrypted, "": SecretNotShown} {
		device, given := &secretDevice{shown: shown}, []byte(text)
		state, err := write(device, SecretResolverFunc(func(_ context.Context, lookup SecretLookup) ([]byte, error) {
			if !reflect.DeepEqual(lookup, SecretLookup{Location: "checkout-probe"}) {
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
		secrets SecretResolver
		path    string
		reason  SecretReason
		changes int
	}{
		{reason: SecretNoResolver},
		{secrets: answers("", ErrSecretNotFound), reason: SecretNotFound},
		{secrets: answers("", errors.New(secretSentinel)), reason: SecretResolverFailed},
		{secrets: answers(text, nil), path: "/Common/absent", reason: SecretNotWritten},
		{device: secretDevice{status: 400}, secrets: answers(text, nil), reason: SecretRefused, changes: 1},
		{device: secretDevice{shown: text}, secrets: answers(text, nil), reason: SecretNotEncrypted, changes: 1},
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

	var rejected *APIError
	var failed *SecretError
	_, err := write(&secretDevice{}, answers(text, nil), "/Common/probe", "description")
	if !errors.As(err, &rejected) || errors.As(err, &failed) || strings.Contains(err.Error(), secretSentinel) {
		t.Errorf("a field that is not for a secret gave %v", err)
	}
	archive := Archive("../../fixtures/estate/checkout.scf", SCF)
	archive.Secrets = answers(text, nil)
	_, err = (Client{Executable: bridge}).Adaptor("east", archive).
		WriteSecret(context.Background(), "ltm monitor http", "/Common/probe", "password", probe)
	if err == nil || errors.As(err, &failed) {
		t.Errorf("an archive gave %v", err)
	}
}

func TestSecretAgent(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to look up secrets")
	}
	ctx := context.Background()
	client := Client{Executable: bridge}
	secrets, err := client.ParseSecretMap(ctx, secretMapText)
	if err != nil {
		t.Fatal(err)
	}
	if secrets.Sources()["vault-prod"] != "vault" || !slices.Equal(secrets.Names(), []string{"checkout-probe"}) {
		t.Fatalf("sources %v, names %v", secrets.Sources(), secrets.Names())
	}
	probe := SecretToken{Secret: "checkout-probe"}
	lookup, err := secrets.Lookup(ctx, "checkout", probe)
	if err != nil || lookup.Location != "kv/shop/probe#password" || lookup.Version != "3" ||
		lookup.Settings["address"] != "https://vault.shop.example:8200" {
		t.Fatalf("lookup %+v: %v", lookup, err)
	}

	reason := func(err error) SecretReason { return secretReason(t, err) }
	if _, err := secrets.Lookup(ctx, "bank", probe); reason(err) != SecretNotAllowed {
		t.Error(err)
	}
	for _, text := range []string{"token = " + secretSentinel, secretMapText + `password = "` + secretSentinel + `"`} {
		_, err := client.ParseSecretMap(ctx, text)
		var rejected *APIError
		if !errors.As(err, &rejected) || rejected.Code != "invalid_request" || strings.Contains(err.Error(), secretSentinel) {
			t.Errorf("unexpected error %v", err)
		}
	}

	answer := func(text string, failure error) SecretAgent {
		return SecretAgent{Map: secrets, Resolvers: map[string]SecretResolver{"vault": answers(text, failure)}}
	}
	if err := answer(secretSentinel, nil).Check(ctx, "checkout", probe); err != nil {
		t.Fatal(err)
	}
	value, err := answer(secretSentinel, nil).Get(ctx, "checkout", probe)
	if err != nil || string(value.Bytes()) != secretSentinel {
		t.Fatal(err)
	}
	failure := errors.New(secretSentinel)
	err = answer("", failure).Check(ctx, "checkout", probe)
	if reason(err) != SecretResolverFailed || !errors.Is(err, failure) {
		t.Error(err)
	}
	if err := answer("", ErrSecretNotFound).Check(ctx, "checkout", probe); reason(err) != SecretNotFound {
		t.Error(err)
	}
	for _, text := range []string{"", "$M$" + secretSentinel, "\xff"} {
		if err := answer(text, nil).Check(ctx, "checkout", probe); reason(err) != SecretInvalidValue {
			t.Error(err)
		}
	}
	if err := (SecretAgent{Map: secrets}).Check(ctx, "checkout", probe); reason(err) != SecretNoResolver {
		t.Error(err)
	}

	// The agent is also the resolver of a driver, and its errors keep their reasons.
	echo := SecretAgent{Map: secrets, Resolvers: map[string]SecretResolver{"vault": SecretResolverFunc(
		func(_ context.Context, lookup SecretLookup) ([]byte, error) {
			return []byte(lookup.Location + " " + lookup.Version + " " + lookup.Application), nil
		})}}
	for token, expected := range map[SecretToken]string{
		probe: "kv/shop/probe#password 3 checkout",
		{Secret: "kv/shop/other", Source: "vault-prod", Version: "4"}: "kv/shop/other 4 checkout",
	} {
		value, err := askDriver(ctx, echo.ForApplication("checkout"), token)
		if err != nil || string(value.Bytes()) != expected {
			t.Errorf("%s: %s %v", token, value.Bytes(), err)
		}
	}
	if _, err := askDriver(ctx, echo.ForApplication("bank"), probe); reason(err) != SecretNotAllowed {
		t.Error(err)
	}
	chain := ChainSecretResolver{answer("", ErrSecretNotFound).ForApplication("checkout"), answers("last", nil)}
	if value, err := askDriver(ctx, chain, probe); err != nil || string(value.Bytes()) != "last" {
		t.Errorf("%s: %v", value.Bytes(), err)
	}

	data, err := os.ReadFile("../../fixtures/estate/checkout-rehearsal.json")
	if err != nil {
		t.Fatal(err)
	}
	var fixture FixtureBackend
	if err := json.Unmarshal(data, &fixture); err != nil {
		t.Fatal(err)
	}
	for index := range fixture.Manifest.Objects {
		if object := &fixture.Manifest.Objects[index]; object.ID.Kind == VirtualKind {
			object.Desired, _ = json.Marshal(map[string]any{"password": SecretToken{Secret: "other"}})
		}
	}
	needed, err := client.Estate(fixture).Secrets(ctx)
	if err != nil || !slices.Equal(needed["east"], []SecretToken{{Secret: "other"}}) {
		t.Fatalf("secrets %v: %v", needed, err)
	}
	check, err := client.Estate(fixture).Check(ctx)
	if err != nil || !check.Ready {
		t.Fatalf("check %+v: %v", check, err)
	}
	fixture.Agents = map[string]*SecretMap{"east": secrets}
	check, err = client.Estate(fixture).Check(ctx)
	if err != nil || check.Ready || !strings.Contains(check.Blockers[0].Reason, "the secret map has no secret other") {
		t.Fatalf("check %+v: %v", check, err)
	}
}
