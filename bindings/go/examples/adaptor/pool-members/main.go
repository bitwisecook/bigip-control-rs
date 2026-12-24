// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command pool-members shows the address and the port of each member of a pool.
//
// The program reads one pool from a device. It changes nothing. Set BIGIP_HOST,
// BIGIP_USERNAME and BIGIP_PASSWORD, then run:
//
//	go run ./adaptor/pool-members /Common/backend
package main

import (
	"context"
	"fmt"
	"log"
	"os"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

func run(ctx context.Context, name string, withMonitor bool) error {
	// Make a driver for iControl REST. The connection opens at the first read.
	driver, err := connect.REST()
	if err != nil {
		return err
	}

	// One load reads the pool with its members, thus all the data has one revision.
	wanted := objects.At[objects.LTMPool](name)
	view, err := connect.Load(ctx, driver, native.LoadOptions{Keys: []native.Key{wanted.NativeKey()}})
	if err != nil {
		return err
	}
	pool, err := objects.Get[objects.LTMPool](view, name)
	if err != nil {
		return err
	}

	// The driver can be unable to prove that the list is complete. Then this call gives an
	// error, and the program does not show a part of the list as if it were all of it.
	members, err := pool.Members()
	if err != nil {
		return err
	}
	for name, member := range members.All() {
		// The endpoint has the address, the route domain and the port of the member.
		endpoint, err := member.Endpoint()
		if err != nil {
			// The node has a host name, and its address is not known here.
			fmt.Println(name, "-")
			continue
		}
		domain := "-"
		if number, ok := endpoint.RouteDomain(); ok {
			domain = fmt.Sprint(number)
		}
		fmt.Println(name, endpoint.Addr(), domain, endpoint.Port())
	}
	if !withMonitor {
		return nil
	}
	return showMonitors(pool)
}

func showMonitors(pool objects.LTMPool) error {
	// The rule tells how many monitors must succeed before a member gets traffic.
	rule, err := pool.Monitor()
	if err != nil {
		return err
	}
	if minimum, ok := rule.Minimum(); ok {
		fmt.Printf("policy at_least:%d\n", minimum)
	} else {
		fmt.Println("policy all_of")
	}
	fmt.Println("revision", connect.Revision(pool))

	// The program did not load the monitors, thus it can show only their names.
	names, err := rule.Monitors().Names()
	if err != nil {
		return err
	}
	for _, name := range names {
		fmt.Println("monitor", name)
	}
	return nil
}

func main() {
	log.SetFlags(0)
	withMonitor := len(os.Args) == 3 && os.Args[2] == "--with-monitor"
	if len(os.Args) != 2 && !withMonitor {
		log.Fatal("usage: pool-members QUALIFIED_POOL [--with-monitor]")
	}
	if err := run(context.Background(), os.Args[1], withMonitor); err != nil {
		log.Fatal(err)
	}
}
