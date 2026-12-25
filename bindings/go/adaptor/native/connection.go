// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"runtime"
	"sort"
	"unsafe"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// Connection is the transport to one authority. It holds no password: at each
// login, the driver asks [Providers.Credentials]. Make one with [HTTPS],
// [SSH], [ShellOverREST], [ASMShell], [File], [Bytes], [Fixture] or
// [Exchange]. A driver keeps a copy, so you can close yours after [Open].
type Connection struct{ h *handle }

// TLSOptions are the TLS settings of an HTTPS connection. With the zero value,
// the certificate of the appliance must come from a public certificate
// authority.
//
// CAFile or CAPEM gives your own certificate authorities, such as that of your
// company. Then only those are trusted. The first call fails with the code
// bigip.transport.certificate if the certificate of the appliance is not from
// them, or does not have the name or the address that you connect to in its
// subject alternative name. The certificate that a new BIG-IP makes for itself
// normally does not have it, so it fails also as its own authority.
//
// [HTTPS] fails with the code bigip.connection.ca if both are set, or one of
// them with InsecureSkipVerify, or if there is no certificate.
type TLSOptions struct {
	// InsecureSkipVerify accepts each certificate. Then the library sends no
	// secret through the connection, because another host could read it.
	InsecureSkipVerify bool
	// CAFile is the path of a PEM file, if it is not empty.
	CAFile string
	// CAPEM is PEM text, if it is not nil.
	CAPEM []byte
}

type connectionMaker func(**C.bigip_connection, **C.bigip_error) C.bigip_result

func newConnection(args *memory, make connectionMaker) (*Connection, error) {
	if args.err != nil {
		return nil, args.err
	}
	if err := checkABI(); err != nil {
		return nil, err
	}
	var made *C.bigip_connection
	var problem *C.bigip_error
	if make(&made, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	connection := &Connection{newHandle(unsafe.Pointer(made), func(p unsafe.Pointer) {
		C.bigip_connection_free((*C.bigip_connection)(p))
	})}
	runtime.SetFinalizer(connection, func(forgotten *Connection) { forgotten.h.close() })
	return connection, nil
}

// from makes a connection from another connection.
func from(base *Connection, what string, make func(*C.bigip_connection, **C.bigip_connection, **C.bigip_error) C.bigip_result) (*Connection, error) {
	if base == nil {
		return nil, argumentError("the " + what + " has no connection")
	}
	ptr, ok := base.h.use()
	if !ok {
		return nil, closedError("connection")
	}
	defer base.h.done()
	return newConnection(&memory{}, func(out **C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return make((*C.bigip_connection)(ptr), out, problem)
	})
}

// HTTPS is HTTPS to a management authority, such as bigip.example:443, for
// one account.
func HTTPS(authority, account string, options TLSOptions) (*Connection, error) {
	var args memory
	defer args.release()
	server, user := args.text(authority, "authority"), args.text(account, "account")
	tls := C.bigip_tls_options{insecure_skip_verify: C.bool(options.InsecureSkipVerify)}
	if options.CAFile != "" {
		tls.ca_file = args.text(options.CAFile, "certificate authority file")
	}
	if options.CAPEM != nil {
		tls.ca_pem = args.text(string(options.CAPEM), "PEM text")
	}
	return newConnection(&args, func(out **C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return C.bigip_connection_https(server, user, &tls, out, problem)
	})
}

// SSH is SSH to an authority, such as bigip.example or bigip.example:2222, for
// one account, with an OpenSSH known-hosts file. The first connection to a new
// host records its key. A changed key fails.
func SSH(authority, account, knownHosts string) (*Connection, error) {
	var args memory
	defer args.release()
	server, user := args.text(authority, "authority"), args.text(account, "account")
	hosts := args.text(knownHosts, "known-hosts file")
	return newConnection(&args, func(out **C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return C.bigip_connection_ssh(server, user, hosts, out, problem)
	})
}

// ShellOverREST is the device shell and tmsh through the iControl REST driver
// of an HTTPS connection, with its login and its account.
func ShellOverREST(https *Connection) (*Connection, error) {
	return from(https, "shell over REST", func(base *C.bigip_connection, out **C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return C.bigip_connection_shell_over_rest(base, out, problem)
	})
}

// ASMShell is the /mgmt/tm/asm routes through the device shell of a
// connection, for [TmshDriver.ASM].
func ASMShell(shell *Connection) (*Connection, error) {
	return from(shell, "ASM shell", func(base *C.bigip_connection, out **C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return C.bigip_connection_asm_shell(base, out, problem)
	})
}

// File is a local file, such as a UCS or an SCF. It is read when a driver asks.
func File(path string) (*Connection, error) {
	var args memory
	defer args.release()
	name := args.text(path, "path")
	return newConnection(&args, func(out **C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return C.bigip_connection_file(name, out, problem)
	})
}

// Bytes is bytes in memory, such as an archive, with a name for provenance.
// The connection keeps a copy.
func Bytes(name string, content []byte) (*Connection, error) {
	var args memory
	defer args.release()
	file := args.text(name, "name")
	var data C.bigip_bytes
	if len(content) != 0 {
		block := args.alloc(uintptr(len(content)))
		copy(unsafe.Slice((*byte)(block), len(content)), content)
		data.data, data.length = (*C.uint8_t)(block), C.size_t(len(content))
	}
	return newConnection(&args, func(out **C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return C.bigip_connection_bytes(file, data, out, problem)
	})
}

// Fixture is the fixture device, for tests: iControl REST and tmsh.
func Fixture(device *FixtureDevice) (*Connection, error) {
	if device == nil {
		return nil, argumentError("the fixture connection has no device")
	}
	ptr, ok := device.h.use()
	if !ok {
		return nil, closedError("fixture device")
	}
	defer device.h.done()
	return newConnection(&memory{}, func(out **C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return C.bigip_connection_fixture((*C.bigip_fixture_device)(ptr), out, problem)
	})
}

// Exchange is iControl REST through your [transport.Exchange], which adds the
// credentials itself. Set verifiesTLS only if it verifies the certificate of
// the appliance, or the appliance is in this process. The library sends a
// secret only through such an exchange, because another host could read it.
func Exchange(exchange transport.Exchange, verifiesTLS bool) (*Connection, error) {
	if exchange == nil {
		return nil, argumentError("the exchange connection has no exchange")
	}
	made, err := newExchange(exchange, verifiesTLS)
	if err != nil {
		return nil, err
	}
	defer C.bigip_exchange_free(made)
	return newConnection(&memory{}, func(out **C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return C.bigip_connection_exchange(made, out, problem)
	})
}

// WithAccount returns a copy of the connection for another account. A driver
// reads the roles of the account at the first qualify, and refuses what they
// do not permit. HTTPS and SSH log in as it.
func (connection *Connection) WithAccount(account string) (*Connection, error) {
	if connection == nil {
		return nil, argumentError("no connection")
	}
	ptr, ok := connection.h.use()
	if !ok {
		return nil, closedError("connection")
	}
	defer connection.h.done()
	var args memory
	defer args.release()
	user := args.text(account, "account")
	return newConnection(&args, func(out **C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return C.bigip_connection_with_account((*C.bigip_connection)(ptr), user, out, problem)
	})
}

// Close frees the connection. A driver that an adaptor has keeps its copy. The
// close of the last user gives the token of an iControl REST login back to the
// device, and waits for it for about 2 seconds at most.
func (connection *Connection) Close() error {
	connection.h.close()
	C.bigip_logout_wait()
	return nil
}

// LogOut gives back the token of each iControl REST login that is left, as the
// Close of each handle does. Call it before a program ends that does not close
// each handle, also before os.Exit or log.Fatal. It waits for the devices for
// about 2 seconds at most.
func LogOut() { C.bigip_logout_all() }

// Driver is a driver for an adaptor: a [RestDriver], a [TmshDriver], a [TmctlDriver], an
// [ArchiveDriver], a [CachedDriver] or a [DriverList].
type Driver interface {
	// make makes the driver of the library. The caller frees it.
	make(authority string) (*C.bigip_driver, error)
}

// Drivers are the drivers of an adaptor: for each authority, one driver or
// more in order. A read uses the next driver only when the one before it did
// not send. A write goes through the first driver that carries the whole
// change. When no driver carries it alone, it runs as ordered groups, which
// need [Transaction.AcceptOrdered]. When two drivers give a field differently,
// the first driver wins. More than one driver for an authority must all be
// REST or tmsh configuration drivers, with optional tmctl statistics drivers.
type Drivers map[string][]Driver

// RestDriver is the iControl REST driver over a connection, for reads and
// writes.
type RestDriver struct {
	Connection *Connection
	// Tmui is the tmui driver of the same device, for the items that only the
	// Configuration utility writes, or nil.
	Tmui *TmuiDriver
	// Name is another name for the driver, for the source of a field, errors and
	// the journal. An empty value is its type, such as rest. Two drivers of a device
	// cannot have the same name. A recovery needs the name that the run had.
	Name string
}

// TmshDriver is the tmsh driver over a connection, for reads and writes.
type TmshDriver struct {
	Connection *Connection
	// Tmui is the tmui driver of the same device, or nil.
	Tmui *TmuiDriver
	// ASM is a carrier of the /mgmt/tm/asm routes, such as an [ASMShell], or
	// nil.
	ASM *Connection
	// Shell is a shell of the same device, for ZoneRunner, or nil.
	Shell *Connection
	// Name is another name for the driver, as in [RestDriver].
	Name string
}

// TmctlDriver reads statistics through a shell connection.
type TmctlDriver struct {
	Connection *Connection
	// Name is another name for the driver, as in [RestDriver].
	Name string
}

// ArchiveDriver is the archive driver (UCS, SCF or QKView) over a connection,
// such as a [File] or [Bytes]. It is read-only.
type ArchiveDriver struct {
	Connection *Connection
	// Name is another name for the driver, as in [RestDriver].
	Name string
}

// ArchiveOptions selects an expected archive format and protected passphrase.
type ArchiveOptions struct {
	// Format is "scf", "ucs", or "qkview". An empty value infers the format.
	Format string
	// Passphrase is a secret reference. The adaptor resolves it only when
	// an encrypted UCS requires a passphrase.
	Passphrase *secret.SecretToken
}

// WithOptions returns a driver that copies the options and keeps the connection.
func (driver ArchiveDriver) WithOptions(options ArchiveOptions) Driver {
	if options.Passphrase != nil {
		token := *options.Passphrase
		options.Passphrase = &token
	}
	return configuredArchiveDriver{driver, options}
}

type configuredArchiveDriver struct {
	ArchiveDriver
	options ArchiveOptions
}

// TmuiDriver is the tmui driver over an HTTPS connection. It is an option of a
// [RestDriver] or a [TmshDriver], and not a driver of an adaptor.
type TmuiDriver struct {
	Connection *Connection
}

type driverMaker func(*C.bigip_connection, **C.bigip_driver, **C.bigip_error) C.bigip_result

// makeDriver makes a driver of the library over a connection. The caller frees
// it.
func makeDriver(connection *Connection, what string, make driverMaker) (*C.bigip_driver, error) {
	if connection == nil {
		return nil, argumentError("the " + what + " has no connection")
	}
	ptr, ok := connection.h.use()
	if !ok {
		return nil, closedError("connection")
	}
	defer connection.h.done()
	var made *C.bigip_driver
	var problem *C.bigip_error
	if make((*C.bigip_connection)(ptr), &made, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	return made, nil
}

// option gives a driver an option of the library. If the option fails, it
// frees the driver.
func option(driver *C.bigip_driver, set func(**C.bigip_error) C.bigip_result) error {
	var problem *C.bigip_error
	if set(&problem) != C.BIGIP_SUCCEEDED {
		C.bigip_driver_free(driver)
		return failure(problem)
	}
	return nil
}

func setTmui(driver *C.bigip_driver, authority string, tmui *TmuiDriver) error {
	if tmui == nil {
		return nil
	}
	made, err := makeDriver(tmui.Connection, "tmui driver of "+authority, func(c *C.bigip_connection, out **C.bigip_driver, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_tmui(c, out, problem)
	})
	if err != nil {
		C.bigip_driver_free(driver)
		return err
	}
	defer C.bigip_driver_free(made)
	return option(driver, func(problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_set_tmui(driver, made, problem)
	})
}

func setConnection(driver *C.bigip_driver, connection *Connection, set func(*C.bigip_connection, **C.bigip_error) C.bigip_result) error {
	if connection == nil {
		return nil
	}
	ptr, ok := connection.h.use()
	if !ok {
		C.bigip_driver_free(driver)
		return closedError("connection")
	}
	defer connection.h.done()
	return option(driver, func(problem **C.bigip_error) C.bigip_result {
		return set((*C.bigip_connection)(ptr), problem)
	})
}

func (driver RestDriver) make(authority string) (*C.bigip_driver, error) {
	made, err := makeDriver(driver.Connection, "REST driver of "+authority, func(c *C.bigip_connection, out **C.bigip_driver, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_rest(c, out, problem)
	})
	if err != nil {
		return nil, err
	}
	if err := setTmui(made, authority, driver.Tmui); err != nil {
		return nil, err
	}
	if err := named(made, driver.Name); err != nil {
		return nil, err
	}
	return made, nil
}

func (driver TmshDriver) make(authority string) (*C.bigip_driver, error) {
	made, err := makeDriver(driver.Connection, "tmsh driver of "+authority, func(c *C.bigip_connection, out **C.bigip_driver, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_tmsh(c, out, problem)
	})
	if err != nil {
		return nil, err
	}
	if err := setTmui(made, authority, driver.Tmui); err != nil {
		return nil, err
	}
	if err := setConnection(made, driver.ASM, func(c *C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_set_asm(made, c, problem)
	}); err != nil {
		return nil, err
	}
	if err := setConnection(made, driver.Shell, func(c *C.bigip_connection, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_set_shell(made, c, problem)
	}); err != nil {
		return nil, err
	}
	if err := named(made, driver.Name); err != nil {
		return nil, err
	}
	return made, nil
}

func (driver TmctlDriver) make(authority string) (*C.bigip_driver, error) {
	made, err := makeDriver(driver.Connection, "tmctl driver of "+authority, func(c *C.bigip_connection, out **C.bigip_driver, problem **C.bigip_error) C.bigip_result {
		return C.bigip_driver_tmctl(c, out, problem)
	})
	if err != nil {
		return nil, err
	}
	if err := named(made, driver.Name); err != nil {
		return nil, err
	}
	return made, nil
}

func (driver ArchiveDriver) make(authority string) (*C.bigip_driver, error) {
	return configuredArchiveDriver{ArchiveDriver: driver}.make(authority)
}

func (driver configuredArchiveDriver) make(authority string) (*C.bigip_driver, error) {
	var args memory
	defer args.release()
	format := args.optional(driver.options.Format, "archive format")
	var token *C.bigip_secret_token
	if driver.options.Passphrase != nil {
		token = args.secretToken(*driver.options.Passphrase)
	}
	if args.err != nil {
		return nil, args.err
	}
	made, err := makeDriver(driver.Connection, "archive driver of "+authority,
		func(c *C.bigip_connection, out **C.bigip_driver, problem **C.bigip_error) C.bigip_result {
			return C.bigip_driver_archive_with_options(c, format, token, out, problem)
		})
	if err != nil {
		return nil, err
	}
	if err := named(made, driver.Name); err != nil {
		return nil, err
	}
	return made, nil
}

// table makes the drivers of the library. The caller frees them.
func (drivers Drivers) table() (*C.bigip_drivers, error) {
	table := C.bigip_drivers_new()
	var args memory
	defer args.release()
	authorities := make([]string, 0, len(drivers))
	for authority := range drivers {
		authorities = append(authorities, authority)
	}
	sort.Strings(authorities)
	for _, authority := range authorities {
		if err := addDrivers(table, &args, authority, drivers[authority]); err != nil {
			C.bigip_drivers_free(table)
			return nil, err
		}
	}
	return table, nil
}

// addDrivers adds the drivers of an authority, in order.
func addDrivers(table *C.bigip_drivers, args *memory, authority string, drivers []Driver) error {
	name := args.text(authority, "authority")
	if args.err != nil {
		return args.err
	}
	if len(drivers) == 0 {
		return argumentError(authority + " has no driver")
	}
	for _, driver := range drivers {
		if driver == nil {
			return argumentError("a driver of " + authority + " is nil")
		}
		made, err := driver.make(authority)
		if err != nil {
			return err
		}
		var problem *C.bigip_error
		result := C.bigip_drivers_add(table, name, made, &problem)
		C.bigip_driver_free(made)
		if result != C.BIGIP_SUCCEEDED {
			return failure(problem)
		}
	}
	return nil
}
