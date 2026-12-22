// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command monitor-timing reads the interval and the timeout of a TCP monitor.
package main

import (
	"context"
	"fmt"
	"log"
	"os"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func run(ctx context.Context, name string) error {
	driver, err := connect.REST()
	if err != nil {
		return err
	}
	monitor, err := connect.Object(ctx, driver, native.Key{Kind: "ltm/monitor/tcp", Name: name})
	if err != nil {
		return err
	}
	interval, err := connect.Value(monitor, "interval")
	if err != nil {
		return err
	}
	timeout, err := connect.Value(monitor, "timeout")
	if err != nil {
		return err
	}
	fmt.Println(interval, timeout, connect.Revision(monitor))
	return nil
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 2 {
		log.Fatal("usage: monitor-timing QUALIFIED_TCP_MONITOR")
	}
	if err := run(context.Background(), os.Args[1]); err != nil {
		log.Fatal(err)
	}
}
