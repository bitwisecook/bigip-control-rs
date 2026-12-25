// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Command as3-tenant shows what AS3 changes for one tenant, and deploys the tenant.
//
// The program needs a BIG-IP with AS3, and the account of an administrator. Without
// --apply, it changes no object of the tenant. With --apply, it changes the device. Set
// BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD, then run:
//
//	go run ./adaptor/as3-tenant declaration.json Shop [--apply]
package main

import (
	"context"
	"fmt"
	"log"
	"os"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

func run(ctx context.Context, file, tenant string, apply bool) error {
	// Read the declaration from the file. A secret must be a token, for example
	// {"secret": "probe", "version": "1"}.
	declaration, err := os.ReadFile(file)
	if err != nil {
		return err
	}

	// Open the device through HTTPS.
	driver, err := connect.REST()
	if err != nil {
		return err
	}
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

	// Make a transaction for one tenant. AS3 owns the full partition of the tenant. The
	// owner is the name of your application. No other owner can change the partition after
	// this. The library makes the request ID.
	change, err := device.AS3Workload(declaration, tenant, "example-shop", "")
	if err != nil {
		return err
	}
	defer change.Close()

	// Compare the declaration with the device. AS3 changes no object of the tenant. AS3
	// keeps a record of the comparison, so the account must have permission to change the
	// device.
	if err := change.Compare(ctx); err != nil {
		return err
	}

	// Show each object that AS3 makes, changes or deletes. AS3 deletes an object that is in
	// the partition and not in the declaration.
	reviews, err := change.TenantReviews()
	if err != nil {
		return err
	}
	for _, review := range reviews {
		fmt.Println("AS3", review.Version)
		for _, item := range review.Changes {
			// AS3 encrypts each secret again, so no comparison shows if a secret is another one.
			effect := string(item.Effect)
			if item.OnlySecrets {
				effect = "can't compare the secret of"
			}
			fmt.Println(effect, item.Kind, item.Path)
		}
	}

	// Show the reasons that stop the change, and the steps without an undo. A device that the
	// laboratory did not test gives the code bigip.qualify.capability.
	preview, err := change.Preview()
	if err != nil {
		return err
	}
	for _, problem := range preview.Blockers() {
		fmt.Println("stopped:", problem)
	}
	for _, problem := range preview.Irreversible() {
		fmt.Println("no undo:", problem)
	}
	if !apply {
		return nil
	}

	// Deploy the tenant. The library compares the stored declaration again before the
	// request. A change of a different program after the preview gives an error, and the
	// device stays the same.
	outcome, err := change.Commit(ctx)
	if err != nil {
		return err
	}
	defer outcome.Close()
	fmt.Println("committed:", outcome.Committed())
	return nil
}

func main() {
	log.SetFlags(0)
	apply := len(os.Args) == 4 && os.Args[3] == "--apply"
	if len(os.Args) != 3 && !apply {
		log.Fatal("usage: as3-tenant DECLARATION TENANT [--apply]")
	}
	if err := run(context.Background(), os.Args[1], os.Args[2], apply); err != nil {
		connect.Fatal(err)
	}

	// Give back the token of the login.
	native.LogOut()
}
