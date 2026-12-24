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
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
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

// Revision returns the revision of an object as text. The device increases it each time
// that the object changes.
func Revision(object objects.Object) string {
	if revision, ok := object.Observation().Revision(); ok {
		return fmt.Sprint(revision)
	}
	return "-"
}
