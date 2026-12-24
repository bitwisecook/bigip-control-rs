// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command managed shows the destination and the pool members of a virtual server that
// is in a folder of a saved configuration.
//
// The program reads an SCF. It does not connect to a device, and it changes nothing.
//
//	go run ./adaptor/managed SNAPSHOT.scf /PARTITION/FOLDER/VIRTUAL
package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"os"
	"path"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

func inspect(ctx context.Context, snapshot, name string) error {
	// Open the file as a device. Close each handle when the function returns.
	file, err := native.File(snapshot)
	if err != nil {
		return err
	}
	defer file.Close()
	adaptor, err := native.Open(ctx, native.Drivers{
		"east": {native.ArchiveDriver{Connection: file}},
	}, native.Providers{})
	if err != nil {
		return err
	}
	defer adaptor.Close()
	device, err := adaptor.Device("east")
	if err != nil {
		return err
	}
	defer device.Close()

	// Load one virtual server, and follow its link to the default pool.
	wanted := objects.At[objects.LTMVirtual](name)
	view, err := device.Load(ctx, native.LoadOptions{
		Keys:   []native.Key{wanted.NativeKey()},
		Follow: []string{"default-pool"},
	})
	if err != nil {
		return err
	}
	defer view.Close()

	// The view now has the two objects. The steps after this one do not read the file.
	server, err := objects.Get[objects.LTMVirtual](view, name)
	if err != nil {
		return err
	}
	destination, err := server.Destination()
	if err != nil {
		return err
	}
	folder := path.Dir(server.Name())
	address := destination.Address().String()
	if destination.Addr().Is6() {
		address = "[" + address + "]"
	}
	fmt.Printf("%s %s/%s:%d\n", folder, folder, address, destination.Port())

	// A virtual server without a default pool is normal, and has no members to show.
	pool, err := server.DefaultPool()
	if errors.Is(err, objects.ErrNotSet) {
		return nil
	} else if err != nil {
		return err
	}

	// The snapshot can lack a part of the member list. Then this call gives an error.
	members, err := pool.Members()
	if err != nil {
		return err
	}
	for name, member := range members.All() {
		endpoint, err := member.Endpoint()
		if err != nil {
			// The name of the member is the name of a host, and the file does not have its address.
			fmt.Println(name, "unresolved")
			continue
		}
		fmt.Println(name, endpoint.Addr(), endpoint.Port())
	}
	return nil
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 3 {
		log.Fatal("usage: managed SNAPSHOT.scf /PARTITION/FOLDER/VIRTUAL")
	}
	if err := inspect(context.Background(), os.Args[1], os.Args[2]); err != nil {
		log.Fatal(err)
	}
}
