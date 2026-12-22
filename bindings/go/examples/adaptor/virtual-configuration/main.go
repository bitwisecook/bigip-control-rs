// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command virtual-configuration reads the destination, the pool and the iRules
// of a virtual server in one load.
package main

import (
	"context"
	"flag"
	"fmt"
	"log"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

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
	virtual, err := connect.Object(ctx, driver, native.Key{Kind: "ltm/virtual", Name: name})
	if err != nil {
		return err
	}
	found, err := connect.Value(virtual, "destination")
	if err != nil {
		return err
	}
	destination, err := model.ParseDestination(found.String())
	if err != nil {
		return err
	}
	pool, err := connect.Optional(virtual, "default-pool")
	if err != nil {
		return err
	}
	rules, err := connect.Optional(virtual, "rules")
	if err != nil {
		return err
	}
	domain := "-"
	if id, ok := destination.RouteDomain(); ok {
		domain = fmt.Sprint(id)
	}
	fmt.Println(destination.Addr(), domain, destination.Port(), connect.Revision(virtual))
	if pool.IsNull() {
		fmt.Println("pool -")
	} else {
		fmt.Println("pool", pool)
	}
	for _, rule := range rules.Items() {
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
