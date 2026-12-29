// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command object shows the fields of one object of any kind.
//
// The program reads one object from a device or from an archive. It changes nothing. To read
// a device, set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD, then run:
//
//	go run ./adaptor/object -from rest ltm/pool /Common/backend
package main

import (
	"context"
	"flag"
	"fmt"
	"log"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

// open makes a driver for the source. Each driver gives the same objects, thus the other
// steps do not change.
func open(source string) (native.Driver, error) {
	switch source {
	case "rest":
		return connect.REST()
	case "ssh":
		return connect.TMSH("ssh")
	case "shell":
		return connect.TMSH("rest")
	}
	// Another word is the path of a file. The library finds the format of the file.
	file, err := native.File(source)
	return native.ArchiveDriver{Connection: file}, err
}

func main() {
	log.SetFlags(0)
	source := flag.String("from", "rest", "rest, ssh, shell (tmsh over HTTPS), or the path of an SCF, a UCS or a QKView")
	flag.Parse()
	if flag.NArg() != 2 {
		log.Fatal("usage: object [-from rest|ssh|shell|FILE] KIND NAME")
	}
	driver, err := open(*source)
	if err != nil {
		log.Fatal(err)
	}

	// Read one object. The kind is a name of the catalogue, such as ltm/pool. The program gets
	// the kind from its user, thus it cannot use a type such as objects.LTMPool here.
	key := native.Key{Kind: flag.Arg(0), Name: flag.Arg(1)}
	view, err := connect.Load(context.Background(), driver, native.LoadOptions{Keys: []native.Key{key}})
	if err != nil {
		connect.Fatal(err)
	}
	object, err := objects.Find(view, key)
	if err != nil {
		connect.Fatal(err)
	}
	fmt.Println(object)

	// Show each field with its state. An unread field is one that the source does not give,
	// thus the program does not know if the object has a value for it.
	for _, field := range object.Observation().Fields() {
		switch field.State {
		case native.Known, native.Opaque:
			fmt.Println(field.Name, field.Value)
		case native.Unread:
			fmt.Println(field.Name, "is not known")
		}
	}
}
