// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Package connect opens a driver for the device in the environment. The other examples
// use it, thus each of them shows only its own subject.
//
// Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD. For a device with a certificate of
// your own certificate authority, also set BIGIP_CA_FILE.
package connect

import (
	"cmp"
	"context"
	"fmt"
	"log"
	"net"
	"os"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

// https makes a connection for iControl REST. It sends nothing until the first read.
func https() (*native.Connection, error) {
	host := os.Getenv("BIGIP_HOST")
	authority := net.JoinHostPort(host, cmp.Or(os.Getenv("BIGIP_REST_PORT"), "443"))

	// Always verify the certificate of a real device. Only the local test server has none.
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
	// The shell of iControl REST runs tmsh through HTTPS. It needs no SSH access.
	if carrier == "rest" {
		connection, err := https()
		if err != nil {
			return native.TmshDriver{}, err
		}
		shell, err := native.ShellOverREST(connection)
		return native.TmshDriver{Connection: shell}, err
	}

	// SSH needs a file with the host keys that you trust. The connection to another host key
	// fails.
	authority := net.JoinHostPort(os.Getenv("BIGIP_HOST"), cmp.Or(os.Getenv("BIGIP_SSH_PORT"), "22"))
	connection, err := native.SSH(authority, os.Getenv("BIGIP_USERNAME"), os.Getenv("BIGIP_KNOWN_HOSTS"))
	return native.TmshDriver{Connection: connection}, err
}

// Providers gives the password when the library logs in.
func Providers() native.Providers {
	// The library asks for the password only when it logs in, and does not keep it.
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
	// An adaptor has one name for each device, and one driver or more for each name.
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

	// This call reads the objects. The view stays valid after the adaptor closes.
	return device.Load(ctx, options)
}

// Revision returns the revision of an object as text. The device increases it each time
// that the object changes.
func Revision(object objects.Object) string {
	if revision, ok := object.Observation().Revision(); ok {
		return fmt.Sprint(revision)
	}
	return "-"
}
