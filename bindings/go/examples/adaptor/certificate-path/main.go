// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command certificate-path shows the certificate and the key of each client SSL
// profile of a virtual server.
//
// The program reads a UCS archive. It does not connect to a device, and it changes nothing.
//
//	go run ./adaptor/certificate-path backup.ucs /Shop/checkout
package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"os"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

func run(ctx context.Context, archive, name string) error {
	// Open the archive as a device. A live device uses the same steps after this one.
	file, err := native.File(archive)
	if err != nil {
		return err
	}
	defer file.Close()
	driver := native.ArchiveDriver{Connection: file}.WithOptions(native.ArchiveOptions{Format: "ucs"})
	adaptor, err := native.Open(ctx, native.Drivers{"backup": {driver}}, native.Providers{})
	if err != nil {
		return err
	}
	defer adaptor.Close()
	device, err := adaptor.Device("backup")
	if err != nil {
		return err
	}
	defer device.Close()

	// Load the virtual servers and all the objects on the two paths.
	// This is the only step that reads. The steps after it use the view.
	view, err := device.Load(ctx, native.LoadOptions{
		Kinds:  []string{objects.KindLTMVirtual},
		Follow: []string{"profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"},
	})
	if err != nil {
		return err
	}
	defer view.Close()
	server, err := objects.Get[objects.LTMVirtual](view, name)
	if err != nil {
		return err
	}

	// A virtual server can have many profiles, for example TCP and HTTP.
	// Use only the client SSL profiles, because they hold the certificates for clients.
	for profile, err := range objects.Of[objects.LTMProfileClientSSL](server.Profiles()).All() {
		if err != nil {
			return err
		}

		// A profile can have more than one pair, for example one for RSA and one for ECDSA.
		entries, err := profile.CertKeyChain()
		if err != nil {
			return err
		}
		for _, entry := range entries.All() {
			if err := show(entry); err != nil {
				return err
			}
		}
	}
	return nil
}

func show(entry objects.LTMProfileClientSSLCertKeyChain) error {
	// Follow the links to the certificate and to the key.
	certificate, certificateErr := entry.Cert()
	key, keyErr := entry.Key()
	if err := errors.Join(certificateErr, keyErr); errors.Is(err, objects.ErrNotSet) {
		// The entry has no certificate or no key, thus there is nothing to compare.
		return nil
	} else if err != nil {
		return err
	}

	// Show the serial number. The library reads it from the certificate file.
	serial, err := certificate.SerialNumber()
	if err != nil {
		return err
	}
	fmt.Println("certificate", certificate.Name(), serial)

	// Compare the public key of the certificate with the public key of the key.
	// A key with a passphrase gives an error, because the archive does not show its public key.
	switch match, err := certificate.Matches(key); {
	case err != nil:
		fmt.Println("no answer:", err)
	case match:
		fmt.Println("the pair matches")
	default:
		fmt.Println("the pair does not match")
	}
	return nil
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 3 {
		log.Fatal("usage: certificate-path ARCHIVE VIRTUAL_SERVER")
	}
	if err := run(context.Background(), os.Args[1], os.Args[2]); err != nil {
		log.Fatal(err)
	}
}
