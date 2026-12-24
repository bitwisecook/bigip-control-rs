// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command archive shows a virtual server with its pool, its monitors and its iRules
// from an archive.
//
// The program does not connect to a device, and it changes nothing. The archive must have
// the objects of the example in one folder. The default folder is /Tenant/App.
//
//	go run ./adaptor/archive scf|ucs|qkview PATH [FOLDER]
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

// must ends the program with the error of a step. A longer program returns the error.
func must[T any](result T, err error) T {
	if err != nil {
		log.Fatal(err)
	}
	return result
}

func main() {
	log.SetFlags(0)
	if len(os.Args) < 3 {
		log.Fatal("usage: archive scf|ucs|qkview PATH [FOLDER]")
	}
	folder := "/Tenant/App"
	if len(os.Args) > 3 {
		folder = os.Args[3]
	}
	ctx := context.Background()

	// Open the archive as a device. The steps after this one are the same for a live device.
	file := must(native.File(os.Args[2]))
	driver := native.ArchiveDriver{Connection: file}.WithOptions(native.ArchiveOptions{Format: os.Args[1]})

	// Load the virtual servers. Follow the links to the pools, the monitors and the iRules.
	// The steps after this one use the view, and do not read the archive.
	view := must(connect.Load(ctx, driver, native.LoadOptions{
		Kinds:  []string{objects.KindLTMVirtual},
		Follow: []string{"default-pool.monitor", "rules"},
	}))
	server := must(objects.Get[objects.LTMVirtual](view, folder+"/checkout"))
	fmt.Println(must(server.Destination()))

	// Follow the link to the default pool. A virtual server without a pool gives ErrNotSet.
	pool := must(server.DefaultPool())
	fmt.Println(pool.Name())

	// Show each iRule and its code, in the order in which BIG-IP runs them.
	for rule, err := range server.Rules().All() {
		rule = must(rule, err)
		fmt.Println(rule.Name())
		fmt.Println(must(rule.Definition()))
	}

	// Show the node of each member. The program did not load the nodes, so it uses only their names.
	for name, member := range must(pool.Members()).All() {
		fmt.Println(name, must(member.NodeLink().Name()))
	}

	showMonitors(pool)
	showDNS(ctx, driver, folder)

	// A QKView can leave data out. Then the list of the iRules gives an error, and is not empty.
	// The error tells the difference between no iRules and iRules that are not known.
	server = must(objects.Get[objects.LTMVirtual](view, folder+"/without-rules"))
	if rules, err := server.Rules().Names(); err != nil {
		fmt.Println("rules are unread")
	} else if len(rules) == 0 {
		fmt.Println("no rules")
	}
}

func showMonitors(pool objects.LTMPool) {
	// The monitor rule tells how many monitors must succeed.
	rule := must(pool.Monitor())
	if minimum, ok := rule.Minimum(); ok {
		fmt.Println("at_least", minimum)
	} else {
		fmt.Println("all_of")
	}

	// The rule also has a link to each monitor. A monitor can have one of many kinds, thus
	// use a type switch. This example shows only the timing of TCP monitors.
	for monitor, err := range rule.Monitors().All() {
		switch monitor := must(monitor, err).(type) {
		case objects.LTMMonitorTCP:
			fmt.Println("tcp", must(monitor.Interval()), must(monitor.Timeout()))
		}
	}
}

func showDNS(ctx context.Context, driver native.Driver, folder string) {
	// Load the DNS objects of the archive. A wide IP has pools, and a DNS pool has members.
	view := must(connect.Load(ctx, driver, native.LoadOptions{
		Kinds: []string{objects.KindGTMWideipA, objects.KindGTMPoolA},
	}))
	wideIP := must(objects.Get[objects.GTMWideipA](view, folder+"/checkout.example.test"))
	fmt.Print(wideIP.Kind(), " ", must(wideIP.PoolLbMode()))
	for name := range must(wideIP.Pools()).All() {
		fmt.Print(" ", name)
	}
	fmt.Println()
	for _, pool := range must(objects.All[objects.GTMPoolA](view)) {
		fmt.Print(pool.Kind(), " ", must(pool.LoadBalancingMode()))
		for name := range must(pool.Members()).All() {
			fmt.Print(" ", name)
		}
		fmt.Println()
	}
}
