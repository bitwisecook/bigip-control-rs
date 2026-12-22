// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command pool-members reads the members of a pool in one load.
package main

import (
	"context"
	"fmt"
	"log"
	"os"

	"example.org/bigip-layers/connect"
	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func run(ctx context.Context, name string, withMonitor bool) error {
	driver, err := connect.REST()
	if err != nil {
		return err
	}
	pool, err := connect.Object(ctx, driver, native.Key{Kind: "ltm/pool", Name: name})
	if err != nil {
		return err
	}
	if _, err := connect.Value(pool, "members"); err != nil {
		return err
	}
	for _, member := range pool.Parts() {
		address, number, hasPort := member.PoolMemberEndpoint()
		if !address.IsValid() {
			fmt.Println(member.Name, "-")
			continue
		}
		domain, port := "-", "-"
		if value, ok := address.RouteDomain(); ok {
			domain = fmt.Sprint(value)
		}
		if hasPort {
			port = fmt.Sprint(number)
		}
		fmt.Println(member.Name, address.Addr, domain, port)
	}
	if !withMonitor {
		return nil
	}
	expression, err := connect.Value(pool, "monitor")
	if err != nil {
		return err
	}
	policy, err := model.ParseMonitorPolicy(ctx, bigip.Client{}, expression.String())
	if err != nil {
		return err
	}
	fmt.Print("policy ", policy.Mode)
	if policy.Minimum != 0 {
		fmt.Print(":", policy.Minimum)
	}
	fmt.Println()
	fmt.Println("revision", connect.Revision(pool))
	for _, monitor := range policy.Monitors {
		fmt.Println("monitor", monitor)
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
