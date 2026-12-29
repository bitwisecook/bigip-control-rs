// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command monitor-timing shows the interval and the timeout of a TCP monitor.
//
// The program reads one monitor from a device. It changes nothing. Set BIGIP_HOST,
// BIGIP_USERNAME and BIGIP_PASSWORD, then run:
//
//	go run ./adaptor/monitor-timing /Common/tcp
package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"os"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

func run(ctx context.Context, name string) error {
	// Make a driver for iControl REST. The connection opens at the first read.
	driver, err := connect.REST()
	if err != nil {
		return err
	}

	// Read only this monitor. The type tells the library which kind of monitor it is.
	wanted := objects.At[objects.LTMMonitorTCP](name)
	view, err := connect.Load(ctx, driver, native.LoadOptions{Keys: []native.Key{wanted.NativeKey()}})
	if err != nil {
		return err
	}
	monitor, err := objects.Get[objects.LTMMonitorTCP](view, name)
	if err != nil {
		return err
	}

	// The two values are integers, and their unit is one second. An error here means that
	// the device did not give the value. The program never shows zero in its place.
	interval, intervalErr := monitor.Interval()
	timeout, timeoutErr := monitor.Timeout()
	if err := errors.Join(intervalErr, timeoutErr); err != nil {
		return err
	}

	// The device increases the revision each time that the monitor changes.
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
