// SPDX-License-Identifier: MIT

// Command https-listener creates an HTTPS virtual server, changes it and removes it.
//
// The program uses a simulated device, so it needs no address and no password. It
// changes only the objects that it creates.
package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"net/netip"
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

const server = "/Common/192.0.2.21:8080"

var (
	pool     = objects.At[objects.LTMPool]("/Common/shop")
	tls      = objects.At[objects.LTMProfileClientSSL]("/Common/shop-tls")
	listener = objects.At[objects.LTMVirtual]("/Common/shop-https")
)

// commit writes the change, and makes sure that the device has it.
func commit(ctx context.Context, tx *native.Transaction) error {
	outcome, err := tx.Commit(ctx)
	if err != nil {
		return err
	}
	defer outcome.Close()
	if !outcome.Committed() {
		return errors.New("the device did not commit the change")
	}
	return nil
}

func create(ctx context.Context, device *native.Device) error {
	// Put all the objects in one transaction. The device creates all of them, or none.
	tx, err := device.Transaction("shop-create")
	if err != nil {
		return err
	}
	defer tx.Close()
	member := pool.NativeKey().Part("ltm/pool/members", server)
	profile := listener.NativeKey().Part("ltm/virtual/profiles", tls.Name())
	for _, key := range []native.Key{pool.NativeKey(), member, tls.NativeKey(), listener.NativeKey(), profile} {
		if err := tx.Add(key, nil); err != nil {
			return err
		}
	}

	// The pool sends the traffic to one web server.
	edit := objects.EditLTMPool(tx, pool).SetLoadBalancingMode(objects.LTMPoolLoadBalancingModeRoundRobin)
	edit.Members(server).SetAddress(model.NewAddress(netip.MustParseAddr("192.0.2.21"))).SetRatio(1)

	// The client SSL profile has the site name that a browser asks for.
	// It uses the certificate and key of its parent profile, which each device has.
	objects.EditLTMProfileClientSSL(tx, tls).SetServerName("shop.example.test")

	// The virtual server receives the HTTPS traffic and sends it to the pool.
	address := model.NewDestination(netip.MustParseAddr("192.0.2.10"), 443)
	objects.EditLTMVirtual(tx, listener).
		SetDestination(address).
		SetIPProtocol(objects.LTMVirtualIPProtocolTCP).
		SetDefaultPool(pool).
		// The profile is for the connections from the clients.
		Profiles(tls.Name()).SetContext(objects.LTMVirtualProfileContextClientside)

	// Read the device, then make sure that nothing blocks the change. The preview writes nothing.
	if err := tx.Load(ctx); err != nil {
		return err
	}
	preview, err := tx.Preview()
	if err != nil {
		return err
	}
	if !preview.Ready() {
		return fmt.Errorf("the change is not ready: %v", preview.Blockers())
	}
	// Write the change.
	return commit(ctx, tx)
}

func show(ctx context.Context, device *native.Device) error {
	// Read the virtual server and the client SSL profile again, and follow the link to the pool.
	view, err := device.Load(ctx, native.LoadOptions{
		Keys: []native.Key{listener.NativeKey()}, Follow: []string{"default-pool"},
	})
	if err != nil {
		return err
	}
	virtual, err := objects.Get[objects.LTMVirtual](view, listener.Name())
	if err != nil {
		return err
	}
	destination, err := virtual.Destination()
	if err != nil {
		return err
	}
	backend, err := virtual.DefaultPool()
	if err != nil {
		return err
	}
	members, err := backend.Members()
	if err != nil {
		return err
	}
	profiles, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{tls.NativeKey()}})
	if err != nil {
		return err
	}
	profile, err := objects.Get[objects.LTMProfileClientSSL](profiles, tls.Name())
	if err != nil {
		return err
	}
	site, err := profile.ServerName()
	if err != nil {
		return err
	}
	// Each line has the address, the site name, and the web server with its ratio.
	for name, member := range members.All() {
		ratio, err := member.Ratio()
		if err != nil {
			return err
		}
		fmt.Println(destination, site, "->", name, "ratio", ratio)
	}
	return nil
}

func change(ctx context.Context, device *native.Device) error {
	// Change the site name of the profile and the ratio of the member, in one transaction.
	tx, err := device.Transaction("shop-change")
	if err != nil {
		return err
	}
	defer tx.Close()
	objects.EditLTMProfileClientSSL(tx, tls).SetServerName("store.example.test")
	objects.EditLTMPool(tx, pool).Members(server).SetRatio(3)
	return commit(ctx, tx)
}

func remove(ctx context.Context, device *native.Device) error {
	// Delete the virtual server first, because it uses the profile and the pool.
	tx, err := device.Transaction("shop-remove")
	if err != nil {
		return err
	}
	defer tx.Close()
	for _, key := range []native.Key{listener.NativeKey(), tls.NativeKey(), pool.NativeKey()} {
		if err := tx.Delete(key); err != nil {
			return err
		}
	}
	return commit(ctx, tx)
}

func run(ctx context.Context) error {
	// The simulated device has one pool, which belongs to another application.
	simulator, err := native.NewFixturePool("/Common/other", []native.FixtureMember{{Name: "/Common/web9:80", Ratio: 1}})
	if err != nil {
		return err
	}
	defer simulator.Close()
	connection, err := native.Fixture(simulator)
	if err != nil {
		return err
	}
	defer connection.Close()
	adaptor, err := native.Open(ctx, native.Drivers{
		"edge": {native.RestDriver{Connection: connection}},
	}, native.Providers{})
	if err != nil {
		return err
	}
	defer adaptor.Close()
	device, err := adaptor.Device("edge")
	if err != nil {
		return err
	}
	defer device.Close()

	for _, step := range []func(context.Context, *native.Device) error{create, show, change, show, remove} {
		if err := step(ctx, device); err != nil {
			return err
		}
	}
	// Read the names again. Only the pool of the other application stays.
	fmt.Print("After the removal:")
	for _, kind := range []string{"ltm/virtual", "ltm/pool"} {
		names, err := device.Names(ctx, kind)
		if err != nil {
			return err
		}
		for _, key := range names {
			fmt.Print(" ", key.Name)
		}
	}
	fmt.Println()
	return nil
}

func main() {
	log.SetFlags(0)
	// The limit is for the waits of the program. A change that the device has goes on after it.
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	if err := run(ctx); err != nil {
		log.Fatal(err)
	}
}
