// SPDX-License-Identifier: MIT

// Command tmsh-change changes the description of a pool through tmsh.
//
// The program writes to the device, and shows the description before and after the change. Set
// BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD. Set BIGIP_TMSH_TRANSPORT to rest for HTTPS,
// or set BIGIP_KNOWN_HOSTS for SSH, then run:
//
//	go run ./driver/tmsh-change /Common/backend "Moved to rack 4"
package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"os"
	"strings"

	"example.org/bigip-layers/connect"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/tmsh"
)

// show reads the pool, and shows its description. A pool without a description shows nothing.
func show(ctx context.Context, driver native.TmshDriver, pool string) error {
	output, err := driver.Read(ctx, connect.Providers(), tmsh.TmshQuery{Component: "ltm pool", Name: pool})
	if err != nil {
		return err
	}
	for _, entry := range output.Entries {
		for _, setting := range entry.Settings {
			if setting.Name == "description" {
				fmt.Printf("%s has description %s\n", pool, setting.Value)
			}
		}
	}
	return nil
}

func run(ctx context.Context, pool, description string) error {
	// The two transports carry the same tmsh commands, thus the other steps do not change.
	driver, err := connect.TMSH(os.Getenv("BIGIP_TMSH_TRANSPORT"))
	if err != nil {
		return err
	}
	if err := show(ctx, driver, pool); err != nil {
		return err
	}

	// Make the command from its parts. The library adds the quotation marks, thus a space or a
	// quotation mark in the description is safe.
	change := tmsh.TmshCommand{Verb: tmsh.TmshModify, Component: "ltm pool", Name: pool,
		Arguments: tmsh.TmshWords("description", description)}
	writer := driver.Writer(connect.Providers())

	// First, ask the device to verify the command in a transaction that it does not submit. The
	// device finds the errors, and changes nothing.
	if err := writer.Transaction(ctx, tmsh.TmshValidate, change); err != nil {
		return err
	}

	// Now run the command. This step changes the device.
	if _, err := writer.Run(ctx, change); err != nil {
		return err
	}

	// Read the pool again, to show the value that the device has now.
	return show(ctx, driver, pool)
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 3 {
		log.Fatal("usage: tmsh-change POOL DESCRIPTION")
	}
	err := run(context.Background(), os.Args[1], os.Args[2])
	native.LogOut()

	// The delivery tells if the command can have reached the device. If it is maybe-delivered,
	// read the pool before you try again.
	var failed *tmsh.TmshError
	if errors.As(err, &failed) {
		log.Fatalf("%s: %v", strings.ToLower(string(failed.Delivery)), failed)
	} else if err != nil {
		log.Fatal(err)
	}
}
