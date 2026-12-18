// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os/exec"
	"reflect"
	"slices"
	"strconv"
	"strings"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
)

// Client runs the bigip-control-bridge program. Each call starts one process.
// The zero value is ready for use.
type Client struct {
	// Executable is a path or a program name. If it is empty, the client runs
	// bigip-control-bridge from PATH.
	Executable string
}

// APIError is a request that the bridge rejected. Message is for people.
// It unwraps to the error of the taxonomy, so errors.Is(err, ErrDenied) and
// [Retryable] work on it.
type APIError struct {
	// Code is the code of the protocol, such as driver_error. Deprecated:
	// use the code and the class of the error that Unwrap gives.
	Code    string
	Message string
	// Record is the whole error as the bridge gave it, or nil.
	Record json.RawMessage

	err error
}

// Error returns the code and the message.
func (err *APIError) Error() string { return err.Code + ": " + err.Message }

// Unwrap returns the error of the taxonomy, from the record of the bridge.
func (err *APIError) Unwrap() error { return err.err }

// Invoke runs one operation and decodes its result into the pointer result. If
// ctx ends, the bridge process stops. A rejected operation returns an APIError,
// which can be in a declared.DeclarationError, a declared.DeclaredApplyError, a
// secret.SecretError or a tmsh.TmshError. Failures of the process and of JSON
// return other errors.
func (client Client) Invoke(ctx context.Context, operation string, input any, result any) error {
	executable := client.Executable
	if executable == "" {
		executable = "bigip-control-bridge"
	}
	request, err := encodeRequest(operation, input)
	if err != nil {
		return err
	}
	// The request can contain a password or the value of a secret.
	defer clear(request)
	cmd := exec.CommandContext(ctx, executable, "binding")
	cmd.Stdin = bytes.NewReader(request)
	data, err := cmd.Output()
	if err != nil {
		return fmt.Errorf("run BIG-IP binding: %w", err)
	}
	return decodeReply(data, result)
}

// encodeRequest writes the request to the library. The public form of a
// transport.ReadDriver has no password or passphrase, so this function puts them
// back in the request only.
func encodeRequest(operation string, input any) ([]byte, error) {
	encoded, err := json.Marshal(struct {
		Version   int    `json:"version"`
		Operation string `json:"operation"`
		Input     any    `json:"input"`
	}{1, operation, input})
	if err != nil {
		return nil, err
	}
	var credentials []credential
	findCredentials(reflect.ValueOf(input), []string{"input"}, &credentials)
	if len(credentials) == 0 {
		return encoded, nil
	}
	defer clear(encoded)
	decoder := json.NewDecoder(bytes.NewReader(encoded))
	decoder.UseNumber()
	var request any
	if err := decoder.Decode(&request); err != nil {
		return nil, err
	}
	for _, credential := range credentials {
		if err := credential.put(request); err != nil {
			return nil, err
		}
	}
	return json.Marshal(request)
}

// credential is the password and the passphrase of one driver in a request, and
// the path to its JSON object.
type credential struct {
	path       []string
	password   string
	passphrase *string
}

// findCredentials finds each driver in value, by the JSON names of the fields
// that hold it. Package transport tells which values are drivers.
func findCredentials(value reflect.Value, path []string, found *[]credential) {
	switch value.Kind() {
	case reflect.Interface, reflect.Pointer:
		if !value.IsNil() {
			findCredentials(value.Elem(), path, found)
		}
	case reflect.Struct:
		if wire.Credentials != nil {
			if password, passphrase, isDriver := wire.Credentials(value); isDriver {
				if password != "" || passphrase != nil {
					*found = append(*found, credential{path, password, passphrase})
				}
				return
			}
		}
		for index := range value.NumField() {
			field := value.Type().Field(index)
			if !field.IsExported() {
				continue
			}
			name, _, _ := strings.Cut(field.Tag.Get("json"), ",")
			switch {
			case name == "-":
				continue
			case name == "" && field.Anonymous:
				findCredentials(value.Field(index), path, found)
				continue
			case name == "":
				name = field.Name
			}
			findCredentials(value.Field(index), append(slices.Clip(path), name), found)
		}
	case reflect.Map:
		if value.Type().Key().Kind() != reflect.String {
			return
		}
		entries := value.MapRange()
		for entries.Next() {
			findCredentials(entries.Value(), append(slices.Clip(path), entries.Key().String()), found)
		}
	case reflect.Slice, reflect.Array:
		for index := range value.Len() {
			findCredentials(value.Index(index), append(slices.Clip(path), strconv.Itoa(index)), found)
		}
	}
}

// put writes the credential into the decoded request.
func (credential credential) put(request any) error {
	node := request
	for _, name := range credential.path {
		switch parent := node.(type) {
		case map[string]any:
			node = parent[name]
		case []any:
			index, err := strconv.Atoi(name)
			if err != nil || index < 0 || index >= len(parent) {
				return errors.New("the request has no place for the password of a driver")
			}
			node = parent[index]
		default:
			return errors.New("the request has no place for the password of a driver")
		}
	}
	fields, ok := node.(map[string]any)
	if !ok {
		return errors.New("the request has no place for the password of a driver")
	}
	if credential.password != "" {
		fields["password"] = credential.password
	}
	if credential.passphrase != nil {
		fields["passphrase"] = *credential.passphrase
	}
	return nil
}

// init gives the request and the reply to the packages of the layers.
func init() {
	wire.Encode, wire.Decode = encodeRequest, decodeReply
}

func decodeReply(data []byte, result any) error {
	var response struct {
		Version int             `json:"version"`
		Result  json.RawMessage `json:"result"`
		Error   json.RawMessage `json:"error"`
	}
	if err := json.Unmarshal(data, &response); err != nil {
		return err
	}
	rejected := len(response.Error) > 0 && string(response.Error) != "null"
	if response.Version != 1 || (len(response.Result) == 0) == !rejected {
		return fmt.Errorf("invalid BIG-IP response envelope")
	}
	if rejected {
		var fields struct {
			Code    string          `json:"code"`
			Legacy  string          `json:"legacy_code"`
			Message string          `json:"message"`
			Detail  json.RawMessage `json:"detail"`
		}
		if err := json.Unmarshal(response.Error, &fields); err != nil {
			return err
		}
		code := fields.Legacy
		if code == "" {
			code = fields.Code
		}
		apiError := &APIError{
			Code: code, Message: fields.Message,
			Record: append(json.RawMessage(nil), response.Error...), err: decodeError(response.Error),
		}
		return failure(apiError, fields.Detail)
	}
	return json.Unmarshal(response.Result, result)
}

// failure returns the error for a rejected operation. The package of a layer
// that sends a detail turns it into its own error type.
func failure(rejected *APIError, detail json.RawMessage) error {
	for _, typed := range []func(error, json.RawMessage) error{wire.SecretFailure, wire.TmshFailure} {
		if typed == nil {
			continue
		}
		if err := typed(rejected, detail); err != nil {
			return err
		}
	}
	if len(detail) == 0 || wire.DeclaredFailure == nil {
		return rejected
	}
	return wire.DeclaredFailure(rejected, detail)
}
