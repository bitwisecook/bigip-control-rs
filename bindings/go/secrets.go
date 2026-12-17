// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"maps"
	"slices"
	"unicode/utf8"
)

// SecretToken says which secret a field uses. Put it in a plan in place of the
// value. Without a Source, Secret is a name that the resolver of the driver or
// the map of the agent has. With a Source, it is a location in that source, such
// as kv/shop/probe#password or the ARN of a secret in AWS. Version is optional.
type SecretToken struct {
	Secret  string `json:"secret"`
	Source  string `json:"source,omitempty"`
	Version string `json:"version,omitempty"`
}

// String returns the token as text for people.
func (token SecretToken) String() string {
	text := token.Secret
	if token.Source != "" {
		text += " in " + token.Source
	}
	if token.Version != "" {
		text += " version " + token.Version
	}
	return text
}

// SecretState is how the device shows a field after the write.
type SecretState string

const (
	// SecretEncrypted means that the device shows text that it encrypted with
	// its master key.
	SecretEncrypted SecretState = "encrypted"
	// SecretNotShown means that the device accepted the change, but it does not
	// show the field. REST also ignores a field that the object does not have,
	// so examine the name of the field.
	SecretNotShown SecretState = "not_shown"
)

// SecretReason is why a secret is not available, or why it is not on the device.
type SecretReason string

const (
	// SecretUnknown means that the map has no secret with this name.
	SecretUnknown SecretReason = "unknown_secret"
	// SecretUnknownSource means that the map has no source with this name.
	SecretUnknownSource SecretReason = "unknown_source"
	// SecretNotAllowed means that the source does not permit this application to
	// use this location.
	SecretNotAllowed SecretReason = "not_allowed"
	// SecretInvalidLocation means that the location has an empty, "." or ".."
	// part.
	SecretInvalidLocation SecretReason = "invalid_location"
	// SecretInvalidToken means that the token has text that is not permitted.
	SecretInvalidToken SecretReason = "invalid_token"
	// SecretNoResolver means that the driver has no resolver, or that the agent
	// has none for the kind of the source.
	SecretNoResolver SecretReason = "no_resolver"
	// SecretNotFound means that the resolver does not have the secret.
	SecretNotFound SecretReason = "not_found"
	// SecretResolverFailed means that the resolver returned another error.
	SecretResolverFailed SecretReason = "resolver_failed"
	// SecretInvalidValue means that the value is empty, is not UTF-8 text or
	// starts with $M$. BIG-IP reads empty text as no password, and $M$ as a value
	// that it encrypted.
	SecretInvalidValue SecretReason = "invalid_value"
	// SecretNotWritten means that the driver did not send the change, for example
	// because the object does not exist.
	SecretNotWritten SecretReason = "not_written"
	// SecretRefused means that the device refused the change.
	SecretRefused SecretReason = "refused"
	// SecretUncertain means that the device possibly has the value. Read the
	// object before you write again.
	SecretUncertain SecretReason = "uncertain"
	// SecretUnconfirmed means that the device accepted the value, but the read
	// after the write failed.
	SecretUnconfirmed SecretReason = "unconfirmed"
	// SecretNotEncrypted means that the device shows the value as clear text.
	// Replace the secret at its source.
	SecretNotEncrypted SecretReason = "not_encrypted"
)

// SecretError is returned if a secret is not available or is not on the device.
//
// Unwrap returns the error of the resolver, or the APIError of the write. Error
// does not include the text of the resolver, because that text can repeat a part
// of the answer from the store.
type SecretError struct {
	Reason  SecretReason `json:"reason"`
	Message string       `json:"message"`
	cause   error
}

// Error returns the message, which never has the value.
func (err *SecretError) Error() string { return err.Message }

// Unwrap returns the cause, or nil.
func (err *SecretError) Unwrap() error { return err.cause }

// secretWriteError returns the SecretError for the detail of a failed write, or
// nil for a failure of another type.
func secretWriteError(failure *APIError, detail json.RawMessage) error {
	var fields struct {
		Secret *struct {
			Reason SecretReason `json:"reason"`
		} `json:"secret"`
	}
	if json.Unmarshal(detail, &fields) != nil || fields.Secret == nil {
		return nil
	}
	return &SecretError{fields.Secret.Reason, failure.Message, failure}
}

// SecretLookup is what a resolver needs to get one secret. Without a SecretMap,
// Location is the text of the token, and Kind, Settings and Application are
// empty.
type SecretLookup struct {
	// Location is where the secret is, such as its path in a store or its name.
	Location string `json:"location"`
	// Source is the name of the source in the token or in the map, or empty.
	Source string `json:"source"`
	// Version is the version to get. If it is empty, the store selects it.
	Version string `json:"version"`
	// Kind is the kind of the source in the map, such as vault.
	Kind string `json:"kind"`
	// Settings are the other fields of the source in the map, such as its
	// address and role.
	Settings map[string]string `json:"settings"`
	// Application is the application that uses the secret.
	Application string `json:"application"`
}

// SecretMap says where an agent gets each secret, and which application can use
// it. You maintain the map on the agent, usually as TOML. It has no secret
// value.
type SecretMap struct {
	client  Client
	fields  json.RawMessage
	sources map[string]string
	names   []string
}

// ParseSecretMap reads a map from TOML text. An error does not repeat the text,
// because the text can have a secret in the wrong place.
func (client Client) ParseSecretMap(ctx context.Context, text string) (*SecretMap, error) {
	var fields json.RawMessage
	if err := client.Invoke(ctx, "secret_map", text, &fields); err != nil {
		return nil, err
	}
	secrets := &SecretMap{client: client}
	return secrets, secrets.UnmarshalJSON(fields)
}

// UnmarshalJSON reads the fields that MarshalJSON returns.
func (secrets *SecretMap) UnmarshalJSON(data []byte) error {
	var fields struct {
		Sources map[string]struct {
			Kind string `json:"kind"`
		} `json:"sources"`
		Secrets map[string]json.RawMessage `json:"secrets"`
	}
	if err := json.Unmarshal(data, &fields); err != nil {
		return errors.New("a secret map must have sources and secrets")
	}
	secrets.fields, secrets.sources, secrets.names = slices.Clone(data), map[string]string{}, nil
	for name, source := range fields.Sources {
		secrets.sources[name] = source.Kind
	}
	for name := range fields.Secrets {
		secrets.names = append(secrets.names, name)
	}
	slices.Sort(secrets.names)
	return nil
}

// Sources returns the kind of each source, by the name of the source.
func (secrets *SecretMap) Sources() map[string]string { return maps.Clone(secrets.sources) }

// Names returns the names that a token can use without a source.
func (secrets *SecretMap) Names() []string { return slices.Clone(secrets.names) }

// MarshalJSON returns the fields of the map.
func (secrets *SecretMap) MarshalJSON() ([]byte, error) { return secrets.fields, nil }

// Lookup finds the source and the location of a token. It does not connect to
// the source. If the map does not permit the lookup, the error is a
// SecretError.
func (secrets *SecretMap) Lookup(ctx context.Context, application string, token SecretToken) (SecretLookup, error) {
	input := struct {
		Map         *SecretMap    `json:"map"`
		Application string        `json:"application"`
		Tokens      []SecretToken `json:"tokens"`
	}{secrets, application, []SecretToken{token}}
	var answers []struct {
		Lookup  SecretLookup `json:"lookup"`
		Refusal *SecretError `json:"refusal"`
	}
	if err := secrets.client.Invoke(ctx, "secret_lookup", input, &answers); err != nil {
		return SecretLookup{}, err
	}
	if len(answers) != 1 {
		return SecretLookup{}, errors.New("invalid BIG-IP secret lookup")
	}
	if refusal := answers[0].Refusal; refusal != nil {
		return SecretLookup{}, refusal
	}
	return answers[0].Lookup, nil
}

// SecretValue is the value of one secret. No format of the package fmt shows
// it, and a conversion to JSON is an error. Call Clear after the write.
type SecretValue struct {
	// If another struct has this one in a private field, fmt cannot call Format
	// and shows the fields. For a function it shows only an address. For a slice,
	// and for a pointer to one, it can show the bytes.
	data func() *[]byte
}

func newSecretValue(data []byte) SecretValue {
	return SecretValue{func() *[]byte { return &data }}
}

// Bytes returns the secret. Clear overwrites the same memory, so do not keep
// the slice. A conversion to a string makes a copy that stays in memory.
func (value SecretValue) Bytes() []byte {
	if value.data == nil {
		return nil
	}
	return *value.data()
}

// Clear overwrites the secret.
func (value SecretValue) Clear() {
	if value.data != nil {
		data := value.data()
		clear(*data)
		*data = nil
	}
}

// Format writes the same text for each verb, and not the secret.
func (SecretValue) Format(state fmt.State, _ rune) {
	_, _ = io.WriteString(state, "SecretValue(hidden)")
}

// MarshalJSON returns an error, because a secret must not be saved.
func (SecretValue) MarshalJSON() ([]byte, error) {
	return nil, errors.New("a SecretValue cannot be saved")
}

// ErrSecretNotFound is the error of a resolver that does not have a secret.
var ErrSecretNotFound = errors.New("the secret resolver does not have the secret")

// SecretResolver gets secrets from one place, such as a store or a file. Write
// one for your store with the client of that store, and put it in the Secrets
// field of a driver:
//
//	type VaultSecretResolver struct{ KV *vault.KVv2 }
//
//	func (resolver VaultSecretResolver) Resolve(ctx context.Context, lookup bigip.SecretLookup) ([]byte, error) {
//		path, field, _ := strings.Cut(lookup.Location, "#")
//		version, err := strconv.Atoi(cmp.Or(lookup.Version, "0")) // 0 is the latest version
//		if err != nil {
//			return nil, err
//		}
//		secret, err := resolver.KV.GetVersion(ctx, path, version)
//		if errors.Is(err, vault.ErrSecretNotFound) {
//			return nil, bigip.ErrSecretNotFound
//		} else if err != nil {
//			return nil, err
//		}
//		text, found := secret.Data[field].(string)
//		if !found {
//			return nil, bigip.ErrSecretNotFound
//		}
//		return []byte(text), nil
//	}
type SecretResolver interface {
	// Resolve returns the value, or ErrSecretNotFound if this place does not have
	// the secret. Another error means that the place cannot answer.
	//
	// The driver calls Resolve one time for each token in a change. It uses the
	// slice without a copy, and then overwrites it. The call can block, so use
	// the context or a timeout.
	Resolve(ctx context.Context, lookup SecretLookup) ([]byte, error)
}

// SecretResolverFunc is a function that is a SecretResolver.
type SecretResolverFunc func(ctx context.Context, lookup SecretLookup) ([]byte, error)

// Resolve calls the function.
func (resolve SecretResolverFunc) Resolve(ctx context.Context, lookup SecretLookup) ([]byte, error) {
	return resolve(ctx, lookup)
}

// askResolver gets a value, and refuses one that BIG-IP would not read as a
// secret.
func askResolver(ctx context.Context, resolver SecretResolver, lookup SecretLookup, token SecretToken) (SecretValue, error) {
	data, err := resolver.Resolve(ctx, lookup)
	value := newSecretValue(data)
	refuse := func(reason SecretReason, message string) (SecretValue, error) {
		value.Clear()
		return SecretValue{}, &SecretError{reason, message, err}
	}
	var refused *SecretError
	switch {
	case errors.As(err, &refused):
		// An agent is also a resolver, and its error already has a reason.
		value.Clear()
		return SecretValue{}, refused
	case errors.Is(err, ErrSecretNotFound):
		return refuse(SecretNotFound, fmt.Sprintf("the secret resolver does not have %s", token))
	case err != nil:
		return refuse(SecretResolverFailed, fmt.Sprintf("the secret resolver failed for %s", token))
	case len(data) == 0 || bytes.HasPrefix(data, []byte("$M$")) || !utf8.Valid(data):
		return refuse(SecretInvalidValue, fmt.Sprintf("the value for %s is empty, is not text or starts with $M$", token))
	}
	return value, nil
}

// WriteSecret writes a secret to one field of an object that exists. The
// component is, for example, ltm monitor http, and the path is the full path of
// the object.
//
// Only the driver gets the value, from its Secrets. This then reads the field
// again, and makes sure that the device encrypted the value. It does not save
// the configuration.
//
// If the value is not available or is not on the device, the error is a
// SecretError. If ctx ends before the result, the device possibly has the value.
// Read the object before you write again.
func (adaptor Adaptor) WriteSecret(ctx context.Context, component, path, field string, token SecretToken) (SecretState, error) {
	if adaptor.settings().Kind == ArchiveDriver {
		return "", errors.New("an archive cannot be changed")
	}
	if adaptor.secrets == nil {
		return "", &SecretError{Reason: SecretNoResolver,
			Message: fmt.Sprintf("%s needs a driver with a secret resolver", token)}
	}
	lookup := SecretLookup{Location: token.Secret, Source: token.Source, Version: token.Version}
	value, err := askResolver(ctx, *adaptor.secrets, lookup, token)
	if err != nil {
		return "", err
	}
	defer value.Clear()
	type target struct {
		Component string `json:"component"`
		Object    string `json:"object"`
		Field     string `json:"field"`
	}
	input := struct {
		Driver ReadDriver  `json:"driver"`
		Target target      `json:"target"`
		Token  SecretToken `json:"token"`
		Value  secretText  `json:"value"`
	}{adaptor.settings(), target{component, path, field}, token, value.Bytes()}
	var result struct {
		State SecretState `json:"state"`
	}
	err = adaptor.invoke(ctx, "secret_write", input, &result)
	return result.State, err
}

// secretText is text in JSON, without a copy to a string.
type secretText []byte

func (text secretText) MarshalText() ([]byte, error) { return text, nil }

// SecretAgent is a secret map with a resolver for each kind of source. Use it in
// an agent that serves the plans of more than one application. The map gives a
// name to each secret, and says which application can use it.
//
//	agent := bigip.SecretAgent{Map: secrets, Resolvers: map[string]bigip.SecretResolver{"vault": resolver}}
//	err := agent.Check(ctx, "shop", token) // before the first write
//	driver.Secrets = agent.ForApplication("shop")
type SecretAgent struct {
	Map *SecretMap
	// Resolvers has the resolver for each kind, such as vault.
	Resolvers map[string]SecretResolver
}

// ForApplication returns the resolver for the driver that writes for one
// application.
func (agent SecretAgent) ForApplication(application string) SecretResolver {
	return SecretResolverFunc(func(ctx context.Context, lookup SecretLookup) ([]byte, error) {
		token := SecretToken{Secret: lookup.Location, Source: lookup.Source, Version: lookup.Version}
		value, err := agent.Get(ctx, application, token)
		return value.Bytes(), err
	})
}

// Check makes sure that the agent can supply a secret now. It gets the value
// and discards it, because only a read shows that the source gives the secret.
func (agent SecretAgent) Check(ctx context.Context, application string, token SecretToken) error {
	value, err := agent.Get(ctx, application, token)
	value.Clear()
	return err
}

// Get returns the value of a secret. A driver that has a resolver from
// ForApplication calls this itself. If the agent cannot supply the secret, the
// error is a SecretError.
func (agent SecretAgent) Get(ctx context.Context, application string, token SecretToken) (SecretValue, error) {
	if agent.Map == nil {
		return SecretValue{}, errors.New("a secret agent must have a map")
	}
	lookup, err := agent.Map.Lookup(ctx, application, token)
	if err != nil {
		return SecretValue{}, err
	}
	resolver := agent.Resolvers[lookup.Kind]
	if resolver == nil {
		return SecretValue{}, &SecretError{Reason: SecretNoResolver,
			Message: fmt.Sprintf("%s needs a secret resolver for the kind %s", token, lookup.Kind)}
	}
	return askResolver(ctx, resolver, lookup, token)
}

// EstateSecrets returns the secrets that the agent of each authority must
// supply. It does not open a connection. Before a deployment, use
// SecretAgent.Check on the agent for each of them.
func (client Client) EstateSecrets(ctx context.Context, manifest Manifest) (map[string][]SecretToken, error) {
	input := struct {
		Manifest Manifest `json:"manifest"`
	}{manifest}
	var secrets map[string][]SecretToken
	err := client.Invoke(ctx, "estate_secrets", input, &secrets)
	return secrets, err
}
