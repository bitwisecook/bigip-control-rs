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
)

// Client runs the bigip-control-bridge program. Each call starts one process.
// The zero value is ready for use.
type Client struct {
	// Executable is a path or a program name. If it is empty, the client runs
	// bigip-control-bridge from PATH.
	Executable string
}

// MonitorPolicy tells BIG-IP which monitors of a pool must succeed.
type MonitorPolicy struct {
	// Mode is inherit, disabled, all_of or at_least.
	Mode string `json:"mode"`
	// Minimum is the number of monitors that must succeed in mode at_least.
	Minimum int `json:"minimum,omitempty"`
	// Monitors are the full paths of the monitors.
	Monitors []string `json:"monitors,omitempty"`
}

// APIError is a request that the bridge rejected. Code is for programs and
// Message is for people.
type APIError struct {
	Code    string `json:"code"`
	Message string `json:"message"`
}

// Error returns the code and the message.
func (err *APIError) Error() string { return err.Code + ": " + err.Message }

// Invoke runs one operation and decodes its result into the pointer result. If
// ctx ends, the bridge process stops. A rejected operation returns an APIError,
// which can be in a [DeclarationError], a [DeclaredApplyError], a
// [SecretError] or a [TmshError]. Failures of the process and of JSON return other errors.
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
// ReadDriver has no password or passphrase, so this function puts them back in
// the request only.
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

// credential is the password and the passphrase of one ReadDriver in a request,
// and the path to its JSON object.
type credential struct {
	path       []string
	password   string
	passphrase *string
}

var readDriverType = reflect.TypeFor[ReadDriver]()

// findCredentials finds each ReadDriver in value, by the JSON names of the
// fields that hold it.
func findCredentials(value reflect.Value, path []string, found *[]credential) {
	switch value.Kind() {
	case reflect.Interface, reflect.Pointer:
		if !value.IsNil() {
			findCredentials(value.Elem(), path, found)
		}
	case reflect.Struct:
		if value.Type() == readDriverType {
			driver := value.Interface().(ReadDriver)
			if driver.Password != "" || driver.Passphrase != nil {
				*found = append(*found, credential{path, driver.Password, driver.Passphrase})
			}
			return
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

func decodeReply(data []byte, result any) error {
	var response struct {
		Version int             `json:"version"`
		Result  json.RawMessage `json:"result"`
		Error   *struct {
			APIError
			Detail json.RawMessage `json:"detail"`
		} `json:"error"`
	}
	if err := json.Unmarshal(data, &response); err != nil {
		return err
	}
	if response.Version != 1 || (len(response.Result) == 0) == (response.Error == nil) {
		return fmt.Errorf("invalid BIG-IP response envelope")
	}
	if response.Error != nil {
		if err := secretWriteError(&response.Error.APIError, response.Error.Detail); err != nil {
			return err
		}
		if err := tmshChangeError(&response.Error.APIError, response.Error.Detail); err != nil {
			return err
		}
		return declaredError(&response.Error.APIError, response.Error.Detail)
	}
	return json.Unmarshal(response.Result, result)
}

// ParseMonitorPolicy reads a monitor expression in tmsh syntax.
func (client Client) ParseMonitorPolicy(ctx context.Context, expression string) (MonitorPolicy, error) {
	var policy MonitorPolicy
	err := client.Invoke(ctx, "monitor_policy", expression, &policy)
	return policy, err
}
