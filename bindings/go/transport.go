// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"strconv"
	"strings"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/library"
)

// RESTOver returns a driver that reads a device through iControl REST with your
// transport. The library makes each request, and decodes and checks each
// response. It operates in this process, and not in a bridge process. Thus the
// program must also import the package native, which needs cgo:
//
//	import _ "github.com/bitwisecook/bigip-control-rs/bindings/go/native"
//
// The transport adds the credentials, and validates the certificate. Set
// TransportVerifiesTLS to send a secret through it:
//
//	type account struct {
//		username, password string
//		next               http.RoundTripper
//	}
//
//	func (account account) RoundTrip(request *http.Request) (*http.Response, error) {
//		request = request.Clone(request.Context())
//		request.SetBasicAuth(account.username, account.password)
//		return account.next.RoundTrip(request)
//	}
//
//	driver := bigip.RESTOver("bigip.example", account{username, password, http.DefaultTransport})
//	driver.TransportVerifiesTLS = true
//
// A request has the context of the call. Its body can contain the value of a
// secret, so do not log it. The library overwrites the body when the transport
// closes it.
//
// If the transport returns an error, the result is not known. The error of the
// call then wraps the error of the transport, but does not include its text. Use
// [errors.As] to get an [APIError] or a [SecretError].
//
// The preview and the deployment of an estate, and [Adaptor.ApplyDeclared], need
// a driver without a transport.
func RESTOver(host string, transport http.RoundTripper) ReadDriver {
	return ReadDriver{Kind: RESTDriver, Host: host, Transport: transport}
}

// transportError is a failure of the library, together with the error of the
// transport.
type transportError struct{ failure, cause error }

func (err *transportError) Error() string   { return err.failure.Error() }
func (err *transportError) Unwrap() []error { return []error{err.failure, err.cause} }

// MarshalJSON returns the public form of the driver, without the password and
// the passphrase, so a log or a stored document never holds them. Only the
// request to the library holds them. It refuses a driver with a Transport,
// because the bridge is another process.
func (driver ReadDriver) MarshalJSON() ([]byte, error) {
	type fields ReadDriver
	if driver.Transport != nil {
		return nil, errors.New("this operation needs a driver without a Transport")
	}
	driver.Password, driver.Passphrase = "", nil
	return json.Marshal(fields(driver))
}

// invokeOn runs an operation on the device of the driver.
func (client Client) invokeOn(ctx context.Context, driver ReadDriver, operation string, input, result any) error {
	if driver.Transport == nil {
		return client.Invoke(ctx, operation, input, result)
	}
	if driver.Kind != RESTDriver || driver.Tmsh {
		return &APIError{"invalid_request", "a Transport requires the native REST driver"}
	}
	if library.Invoke == nil {
		return &APIError{"invalid_request", "a driver with a Transport requires cgo, and an import of " +
			"github.com/bitwisecook/bigip-control-rs/bindings/go/native"}
	}
	request, err := requestWithoutDriver(operation, input)
	if err != nil {
		return err
	}
	// The request can contain the value of a secret.
	defer clear(request)
	reply, cause, err := library.Invoke(ctx, request, driver.baseURL(), driver.Transport, driver.TransportVerifiesTLS)
	if err != nil {
		return fmt.Errorf("run BIG-IP library: %w", err)
	}
	err = decodeReply(reply, result)
	if err != nil && cause != nil {
		return &transportError{err, cause}
	}
	return err
}

func requestWithoutDriver(operation string, input any) ([]byte, error) {
	encoded, err := json.Marshal(input)
	if err != nil {
		return nil, err
	}
	defer clear(encoded)
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(encoded, &fields); err != nil {
		return nil, err
	}
	delete(fields, "driver")
	defer func() {
		for _, value := range fields {
			clear(value)
		}
	}()
	return encodeRequest(operation, fields)
}

func (driver ReadDriver) baseURL() string {
	host := strings.Trim(driver.Host, "[]")
	if driver.Port != 0 {
		return "https://" + net.JoinHostPort(host, strconv.Itoa(int(driver.Port)))
	}
	if strings.Contains(host, ":") {
		host = "[" + host + "]"
	}
	return "https://" + host
}

// connected returns the driver with its transport.
func (adaptor Adaptor) connected() ReadDriver {
	driver := adaptor.settings()
	if adaptor.transport != nil {
		driver.Transport = *adaptor.transport
	}
	return driver
}

// invoke runs an operation on the device of the adaptor.
func (adaptor Adaptor) invoke(ctx context.Context, operation string, input, result any) error {
	return adaptor.client.invokeOn(ctx, adaptor.connected(), operation, input, result)
}
