// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package connect opens a driver for the device in the environment. The other
// examples use it.
package connect

import (
	"cmp"
	"context"
	"fmt"
	"log"
	"net"
	"os"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func https() (*native.Connection, error) {
	host := os.Getenv("BIGIP_HOST")
	authority := net.JoinHostPort(host, cmp.Or(os.Getenv("BIGIP_REST_PORT"), "443"))
	// Only the fixture of the tests has a certificate that nobody signed.
	fixture := host == "127.0.0.1" && os.Getenv("BIGIP_REST_TEST_INSECURE") == "1"
	return native.HTTPS(authority, os.Getenv("BIGIP_USERNAME"), native.TLSOptions{
		InsecureSkipVerify: fixture,
		// The certificate authority of your company or lab, if it is not a public one.
		CAFile: os.Getenv("BIGIP_CA_FILE"),
	})
}

// REST returns the iControl REST driver.
func REST() (native.RestDriver, error) {
	connection, err := https()
	return native.RestDriver{Connection: connection}, err
}

// TMSH returns the tmsh driver over "ssh", or over "rest": the shell of iControl
// REST.
func TMSH(carrier string) (native.TmshDriver, error) {
	if carrier == "rest" {
		connection, err := https()
		if err != nil {
			return native.TmshDriver{}, err
		}
		shell, err := native.ShellOverREST(connection)
		return native.TmshDriver{Connection: shell}, err
	}
	authority := net.JoinHostPort(os.Getenv("BIGIP_HOST"), cmp.Or(os.Getenv("BIGIP_SSH_PORT"), "22"))
	connection, err := native.SSH(authority, os.Getenv("BIGIP_USERNAME"), os.Getenv("BIGIP_KNOWN_HOSTS"))
	return native.TmshDriver{Connection: connection}, err
}

// Providers gives the password when the library logs in.
func Providers() native.Providers {
	return native.Providers{Credentials: func(context.Context, string, string) ([]byte, error) {
		return []byte(os.Getenv("BIGIP_PASSWORD")), nil
	}}
}

// Fatal ends an example with an error, and gives back the tokens of its logins.
func Fatal(err error) {
	native.LogOut()
	log.Fatal(err)
}

// Load reads objects of one device.
func Load(ctx context.Context, driver native.Driver, options native.LoadOptions) (*native.View, error) {
	adaptor, err := native.Open(ctx, native.Drivers{"site": {driver}}, Providers())
	if err != nil {
		return nil, err
	}
	defer adaptor.Close()
	device, err := adaptor.Device("site")
	if err != nil {
		return nil, err
	}
	defer device.Close()
	return device.Load(ctx, options)
}

// Object reads one object of a device.
func Object(ctx context.Context, driver native.Driver, key native.Key) (*native.Observation, error) {
	view, err := Load(ctx, driver, native.LoadOptions{Keys: []native.Key{key}})
	if err != nil {
		return nil, err
	}
	return Get(view, key)
}

// Get finds an object that the device has.
func Get(view *native.View, key native.Key) (*native.Observation, error) {
	object, ok := view.Get(key)
	if !ok || object.Presence() != native.Present {
		return nil, fmt.Errorf("%s is not available", key)
	}
	return object, nil
}

// Value gives the value of a field that the object must have.
func Value(object *native.Observation, name string) (native.Value, error) {
	value, err := Optional(object, name)
	if err == nil && value.IsNull() {
		err = fmt.Errorf("%s has no %s", object.Key(), name)
	}
	return value, err
}

// Optional gives the value of a field, or a null value if the object has none. A
// field that the driver did not read is an error.
func Optional(object *native.Observation, name string) (native.Value, error) {
	field, ok := object.Field(name)
	switch {
	case ok && field.State == native.Known:
		return field.Value, nil
	case ok && (field.State == native.Unset || field.State == native.Null):
		return native.Value{}, nil
	}
	return native.Value{}, fmt.Errorf("%s: the %s is not known", object.Key(), name)
}

// Revision gives the generation of an object.
func Revision(object *native.Observation) string {
	if revision, ok := object.Revision(); ok {
		return fmt.Sprint(revision)
	}
	return "-"
}
