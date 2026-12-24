// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command virtual-configuration shows the destination, the pool and the iRules of a
// virtual server.
//
// The program reads one virtual server from a device. It changes nothing. Set BIGIP_HOST,
// BIGIP_USERNAME and BIGIP_PASSWORD, then run:
//
//	go run ./adaptor/virtual-configuration /Common/checkout
package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"log"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

// open makes a driver for tmsh or for iControl REST. The two give the same objects, thus
// the other steps do not change.
func open(tmsh bool) (native.Driver, error) {
	if tmsh {
		return connect.TMSH("rest")
	}
	return connect.REST()
}

func run(ctx context.Context, name string, tmsh bool) error {
	driver, err := open(tmsh)
	if err != nil {
		return err
	}

	// Read only this virtual server. The load does not follow its links.
	wanted := objects.At[objects.LTMVirtual](name)
	view, err := connect.Load(ctx, driver, native.LoadOptions{Keys: []native.Key{wanted.NativeKey()}})
	if err != nil {
		return err
	}
	server, err := objects.Get[objects.LTMVirtual](view, name)
	if err != nil {
		return err
	}

	// The destination is a value with an address, a port and a route domain. A virtual
	// server without a route domain of its own uses that of its partition.
	destination, err := server.Destination()
	if err != nil {
		return err
	}

	// Follow the link to the pool by name. The link has the name, although the load did not
	// read the pool. A virtual server without a pool is normal, for example if an iRule
	// selects one.
	pool, err := server.DefaultPoolLink().Name()
	if errors.Is(err, objects.ErrNotSet) {
		pool = "-"
	} else if err != nil {
		return err
	}

	// BIG-IP runs the iRules in this order.
	rules, err := server.Rules().Names()
	if err != nil {
		return err
	}

	// Show the values only now, thus the program shows all of them or an error.
	domain := "-"
	if number, ok := destination.RouteDomain(); ok {
		domain = fmt.Sprint(number)
	}
	fmt.Println(destination.Addr(), domain, destination.Port(), connect.Revision(server))
	fmt.Println("pool", pool)
	for _, rule := range rules {
		fmt.Println("rule", rule)
	}
	return nil
}

func main() {
	log.SetFlags(0)
	tmsh := flag.Bool("tmsh", false, "read through tmsh over HTTPS")
	flag.Parse()
	if flag.NArg() != 1 {
		log.Fatal("usage: virtual-configuration [-tmsh] QUALIFIED_VIRTUAL")
	}
	if err := run(context.Background(), flag.Arg(0), *tmsh); err != nil {
		log.Fatal(err)
	}
}
