// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"fmt"
	"log"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func inspect(ctx context.Context, snapshot, path string) error {
	appliance := adaptor.New((bigip.Client{}), "east", transport.Archive(snapshot, transport.SCF))
	virtual, err := appliance.VirtualServer(path)
	if err != nil {
		return err
	}
	destination, err := virtual.Destination(ctx)
	if err != nil {
		return err
	}
	fmt.Println(virtual.Path().Folder(), destination)
	pool, err := virtual.Pool(ctx)
	if err != nil || pool == nil {
		return err
	}
	members, err := pool.Members(ctx)
	if err != nil {
		return err
	}
	for _, member := range members {
		if member.Endpoint == nil {
			fmt.Println(member.Name, "unresolved")
			continue
		}
		port, hasPort := member.Endpoint.Port()
		fmt.Println(member.Name, member.Endpoint.IP(), port, hasPort)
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
