// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package secret

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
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

// askDriver gets a value through the resolver.
func askDriver(ctx context.Context, resolver SecretResolver, token SecretToken) (SecretValue, error) {
	return Resolve(ctx, resolver, SecretLookup{Location: token.Secret, Source: token.Source, Version: token.Version}, token)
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

const secretFiles = "../../../fixtures/secrets/"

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
