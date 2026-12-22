// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command object reads one object of any kind, and prints the fields that it has.
package main

import (
	"context"
	"flag"
	"fmt"
	"log"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func open(source string) (native.Driver, error) {
	switch source {
	case "rest":
		return connect.REST()
	case "ssh":
		return connect.TMSH("ssh")
	case "shell":
		return connect.TMSH("rest")
	}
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
	object, err := connect.Object(context.Background(), driver, native.Key{Kind: flag.Arg(0), Name: flag.Arg(1)})
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(object.Key())
	for _, field := range object.Fields() {
		switch field.State {
		case native.Known, native.Opaque:
			fmt.Println(field.Name, field.Value)
		case native.Unread:
			fmt.Println(field.Name, "is not known")
		}
	}
}
