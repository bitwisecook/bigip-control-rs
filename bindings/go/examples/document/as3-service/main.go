// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command as3-service shows the pool and the certificates of each HTTPS service
// in an AS3 declaration.
//
// The program reads a file. It does not connect to a device, and it changes nothing.
//
//	go run ./document/as3-service declaration.json
package main

import (
	"errors"
	"fmt"
	"log"
	"os"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/document"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/document/as3"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

func run(name string) error {
	// Read the declaration. The library finds each block, each default and each link.
	text, err := os.ReadFile(name)
	if err != nil {
		return err
	}
	declaration, err := as3.Parse(text)
	if err != nil {
		return err
	}

	// Show what does not follow the types of AS3. The program continues, because a warning
	// can be correct for another version of AS3.
	for _, finding := range declaration.Findings() {
		fmt.Println(finding)
	}

	// Take each HTTPS service, in each application of each tenant.
	for path, service := range document.All[as3.ServiceHTTPS](declaration) {
		// The declaration does not have to give the port. Its default is then 443.
		port, err := service.VirtualPort()
		if err != nil {
			return err
		}
		fmt.Printf("%s, port %s\n", path, port)

		if err := showPool(service); err != nil {
			return err
		}
		if err := showCertificates(service); err != nil {
			return err
		}
	}
	return nil
}

func showPool(service as3.ServiceHTTPS) error {
	// Follow the link to the pool. A service without a pool is not a fault.
	pool, err := service.Pool().Object()
	if errors.Is(err, objects.ErrNotSet) {
		return nil
	} else if err != nil {
		return err
	}

	// Show the load balancing mode. It is a word type with a constant for each known mode.
	mode, err := pool.LoadBalancingMode()
	if err != nil {
		return err
	}
	fmt.Printf("  pool %s, %s\n", pool, mode)
	return nil
}

func showCertificates(service as3.ServiceHTTPS) error {
	// This property can have values of some types. Ask the value for the type that you need.
	// The service can also use a client SSL profile that is already on the device.
	value, err := service.ServerTLS()
	if errors.Is(err, objects.ErrNotSet) {
		return nil
	} else if err != nil {
		return err
	}
	block, _ := value.Object()
	tls, ok := document.As[as3.TLSServer](block)
	if !ok {
		return nil
	}

	// Follow the link of each entry to its certificate. The private key is in the same block.
	entries, err := tls.Certificates()
	if err != nil {
		return err
	}
	for _, entry := range entries {
		certificate, err := entry.Certificate().Object()
		if err != nil {
			return err
		}
		if certificate.Node().Has("privateKey") {
			fmt.Printf("  certificate %s, with its key\n", certificate)
		} else {
			fmt.Printf("  certificate %s, without a key\n", certificate)
		}
	}
	return nil
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 2 {
		log.Fatal("usage: as3-service DECLARATION")
	}
	if err := run(os.Args[1]); err != nil {
		log.Fatal(err)
	}
}
