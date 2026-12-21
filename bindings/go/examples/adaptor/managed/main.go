// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"fmt"
	"log"
	"os"
	"path"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
)

func inspect(ctx context.Context, snapshot, name string) error {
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

	key, err := device.Key("ltm/virtual", name)
	if err != nil {
		return err
	}
	view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{key}, Follow: []string{"default-pool"}})
	if err != nil {
		return err
	}
	defer view.Close()

	virtual, ok := view.Get(key)
	if !ok || virtual.Presence() != native.Present {
		return fmt.Errorf("%s: virtual server unavailable", name)
	}
	destination, ok := virtual.Field("destination")
	if !ok || destination.State != native.Known || destination.Value.Kind() != native.EndpointValue {
		return fmt.Errorf("%s: destination unavailable", name)
	}
	endpoint, err := model.ParseDestination(destination.Value.String())
	if err != nil {
		return err
	}
	folder := path.Dir(virtual.Key().Name)
	address := endpoint.Address().String()
	if endpoint.Addr().Is6() {
		address = "[" + address + "]"
	}
	fmt.Printf("%s %s/%s:%d\n", folder, folder, address, endpoint.Port())

	poolField, ok := virtual.Field("default-pool")
	if ok && (poolField.State == native.Unset || poolField.State == native.Null) {
		return nil
	}
	poolName, isText := poolField.Value.Text()
	if !ok || poolField.State != native.Known || !isText {
		return fmt.Errorf("%s: default pool unavailable", name)
	}
	if poolName == "" || poolName == "none" {
		return nil
	}
	pool, ok := view.Get(native.Key{Kind: "ltm/pool", Name: poolName})
	if !ok || pool.Presence() != native.Present {
		return fmt.Errorf("%s: pool unavailable", poolName)
	}
	members, ok := pool.Field("members")
	if !ok || members.State != native.Known || members.Value.Kind() != native.ListValue {
		return fmt.Errorf("%s: pool members unavailable", poolName)
	}
	for _, member := range pool.Parts() {
		address, port, hasPort := member.PoolMemberEndpoint()
		if !address.IsValid() {
			fmt.Println(member.Name, "unresolved")
			continue
		}
		fmt.Println(member.Name, address.Addr, port, hasPort)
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
