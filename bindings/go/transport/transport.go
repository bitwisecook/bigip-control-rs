// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package transport has the settings of a driver: an archive, or a device
// over iControl REST or SSH. With [RESTOver], the library sends the requests of
// a driver through your own [net/http.RoundTripper]. An [Exchange] is your own
// sender of iControl REST requests, for a connection of the package
// adaptor/native.
package transport

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"reflect"
	"strconv"
	"strings"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/library"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/internal/wire"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
)

// DriverKind selects how the library reads the configuration.
type DriverKind string

const (
	ArchiveDriver DriverKind = "archive"
	RESTDriver    DriverKind = "rest"
	SSHDriver     DriverKind = "ssh"
)

// ReadDriver selects an archive, or a device over REST or SSH. The bridge gets
// the credentials on its standard input, thus they do not appear in its
// arguments.
//
// If VerifyTLS is nil, the driver validates the certificate. If Port is zero,
// the driver uses 443 for REST and 22 for SSH. If TimeoutSeconds is zero, the
// limit of a REST read is 30 seconds.
//
// Secrets gets the value of a SecretToken immediately before
// adaptor.Adaptor.WriteSecret sends it. It is for a device, and not for an
// archive.
//
// Transport sends the REST requests of the library in this process. Then Host
// and Port are only for the URL, and the other connection fields have no effect.
// See [RESTOver]. Set TransportVerifiesTLS if Transport verifies the certificate
// of the appliance. The library sends a secret only through a transport that
// does, because another host could read it.
type ReadDriver struct {
	Kind           DriverKind `json:"kind"`
	Path           string     `json:"path,omitempty"`
	Format         string     `json:"format,omitempty"`
	Passphrase     *string    `json:"passphrase,omitempty"`
	Host           string     `json:"host,omitempty"`
	Port           uint16     `json:"port,omitempty"`
	Username       string     `json:"username,omitempty"`
	Password       string     `json:"password,omitempty"`
	VerifyTLS      *bool      `json:"verify_tls,omitempty"`
	TimeoutSeconds float64    `json:"timeout_seconds,omitempty"`
	Tmsh           bool       `json:"tmsh,omitempty"`
	KnownHosts     string     `json:"known_hosts,omitempty"`

	Secrets              secret.SecretResolver `json:"-"`
	Transport            http.RoundTripper     `json:"-"`
	TransportVerifiesTLS bool                  `json:"-"`
}

// String returns the fields without the password, the passphrase, the resolver
// and the transport.
func (driver ReadDriver) String() string {
	type fields ReadDriver
	driver.Password, driver.Passphrase, driver.Secrets, driver.Transport = "", nil, nil, nil
	return fmt.Sprintf("%+v", fields(driver))
}

// GoString returns the same text as String.
func (driver ReadDriver) GoString() string { return driver.String() }

var readDriverType = reflect.TypeFor[ReadDriver]()

// init tells the package bigip how to find the credentials of a driver in a
// request.
func init() {
	wire.Credentials = func(value reflect.Value) (string, *string, bool) {
		if value.Type() != readDriverType {
			return "", nil, false
		}
		driver := value.Interface().(ReadDriver)
		return driver.Password, driver.Passphrase, true
	}
}

// ArchiveFormat is the type of a saved configuration file.
type ArchiveFormat string

const (
	SCF    ArchiveFormat = "scf"
	UCS    ArchiveFormat = "ucs"
	QKView ArchiveFormat = "qkview"
)

// Archive selects a saved configuration file as the source of reads.
func Archive(path string, format ArchiveFormat) ReadDriver {
	return ReadDriver{Kind: ArchiveDriver, Path: path, Format: string(format)}
}

// REST returns a driver that reads a device through iControl REST. It validates
// the TLS certificate.
func REST(host, username, password string) ReadDriver {
	return ReadDriver{Kind: RESTDriver, Host: host, Username: username, Password: password}
}

// TMSHOverSSH returns a driver that runs tmsh over SSH. The host key must be in
// the known-hosts file.
func TMSHOverSSH(host, username, password, knownHosts string) ReadDriver {
	return ReadDriver{Kind: SSHDriver, Host: host, Username: username, Password: password, KnownHosts: knownHosts}
}

// TMSHOverREST changes a REST driver to run tmsh through iControl REST.
func TMSHOverREST(driver ReadDriver) (ReadDriver, error) {
	if driver.Kind != RESTDriver || driver.Transport != nil {
		return ReadDriver{}, fmt.Errorf("tmsh over HTTPS requires a REST driver without a Transport")
	}
	driver.Tmsh = true
	return driver, nil
}

// RESTOver returns a driver that reads a device through iControl REST with your
// transport. The library makes each request, and decodes and checks each
// response. It operates in this process, and not in a bridge process. Thus the
// program must also import the package native, which needs cgo:
//
//	import _ "github.com/bitwisecook/bigip-control-rs/bindings/go/transport/native"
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
//	driver := transport.RESTOver("bigip.example", account{username, password, http.DefaultTransport})
//	driver.TransportVerifiesTLS = true
//
// A request has the context of the call. Its body can contain the value of a
// secret, so do not log it. The library overwrites the body when the transport
// closes it.
//
// If the transport returns an error, the result is not known. The error of the
// call then wraps the error of the transport, but does not include its text. Use
// [errors.As] to get a [bigip.APIError] or a [secret.SecretError].
//
// The preview and the deployment of an estate, and adaptor.Adaptor.ApplyDeclared,
// need a driver without a transport.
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

// Invoke runs an operation on the device of the driver, and decodes its result
// into the pointer result. Without a Transport, the bridge runs it, as
// [bigip.Client.Invoke] does. With one, the library runs it in this process,
// without the field driver of the input. The input must hold the driver without
// its Transport.
func Invoke(ctx context.Context, client bigip.Client, driver ReadDriver, operation string, input, result any) error {
	if driver.Transport == nil {
		return client.Invoke(ctx, operation, input, result)
	}
	if driver.Kind != RESTDriver || driver.Tmsh {
		return &bigip.APIError{Code: "invalid_request", Message: "a Transport requires the native REST driver"}
	}
	if library.Invoke == nil {
		return &bigip.APIError{Code: "invalid_request", Message: "a driver with a Transport requires cgo, and an import of " +
			"github.com/bitwisecook/bigip-control-rs/bindings/go/transport/native"}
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
	err = wire.Decode(reply, result)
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
	return wire.Encode(operation, fields)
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
