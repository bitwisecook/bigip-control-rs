// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command cached-drivers shows the pools of a device from a cache, and then from
// the device.
//
// The program connects to a device over HTTPS and SSH. It only reads, and it changes
// nothing. Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS first.
// With BIGIP_TMSH_TRANSPORT=rest, it sends the tmsh commands over iControl REST and does
// not use SSH.
//
//	go run ./adaptor/cached-drivers
package main

import (
	"context"
	"fmt"
	"os"
	"time"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

func run(ctx context.Context) error {
	// Make one driver for each connection. This step does not connect to the device.
	rest, err := connect.REST()
	if err != nil {
		return err
	}
	defer rest.Connection.Close()
	tmsh, err := connect.TMSH(os.Getenv("BIGIP_TMSH_TRANSPORT"))
	if err != nil {
		return err
	}
	defer tmsh.Connection.Close()

	// Put the two drivers in a list. A read uses iControl REST first.
	// The tmsh driver gives what iControl REST does not have.
	both := native.DriverList{rest, tmsh}

	// Put a cache in front of the list. It keeps each answer for a maximum of five minutes.
	// The result is a driver, so you can also put it in another list.
	driver := native.CachedDriver{Driver: both, MaxAge: 5 * time.Minute}

	// Open the device. The adaptor does not know that the driver has a cache.
	adaptor, err := native.Open(ctx, native.Drivers{"site": {driver}}, connect.Providers())
	if err != nil {
		return err
	}
	defer adaptor.Close()
	device, err := adaptor.Device("site")
	if err != nil {
		return err
	}
	defer device.Close()

	// Load the pools two times. The first load reads from the device.
	// The second load uses the cache and sends no request.
	pools := native.LoadOptions{Kinds: []string{objects.KindLTMPool}}
	if _, err := device.Load(ctx, pools); err != nil {
		return err
	}
	view, err := device.Load(ctx, pools)
	if err != nil {
		return err
	}

	// Show each pool. The types and the links are the same as without a cache.
	found, err := objects.All[objects.LTMPool](view)
	if err != nil {
		return err
	}
	for _, pool := range found {
		members, err := pool.Members()
		if err != nil {
			return err
		}
		fmt.Printf("%s: %d members\n", pool.Name(), members.Len())
	}

	// Show the age of the data. The view keeps the time at which the device answered.
	if read, ok := view.ReadAt(); ok {
		fmt.Printf("the data is %d seconds old\n", int(time.Since(read).Seconds()))
	}

	// Load the pools from the device again. Use this step when the age of the data is important.
	// The cache keeps the new answer. A write always reads from the device, so it does not need this step.
	pools.MaxAge = new(time.Duration(0))
	fresh, err := device.Load(ctx, pools)
	if err != nil {
		return err
	}
	now, err := objects.All[objects.LTMPool](fresh)
	if err != nil {
		return err
	}
	fmt.Printf("the device has %d pools now\n", len(now))

	// Show what the cache holds, and how many answers it gave.
	caches, err := device.Caches()
	if err != nil {
		return err
	}
	for _, cache := range caches {
		fmt.Printf("%d answers kept, %d given\n", cache.Entries, cache.Hits)
	}
	return nil
}

func main() {
	if err := run(context.Background()); err != nil {
		connect.Fatal(err)
	}
}
