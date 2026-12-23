// SPDX-License-Identifier: MIT

// Command tmsh-change reads the description of a pool through tmsh, and changes
// it.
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
	driver, err := connect.TMSH(os.Getenv("BIGIP_TMSH_TRANSPORT"))
	if err != nil {
		return err
	}
	if err := show(ctx, driver, pool); err != nil {
		return err
	}
	change := tmsh.TmshCommand{Verb: tmsh.TmshModify, Component: "ltm pool", Name: pool,
		Arguments: tmsh.TmshWords("description", description)}
	writer := driver.Writer(connect.Providers())
	// The device finds the errors, and changes nothing.
	if err := writer.Transaction(ctx, tmsh.TmshValidate, change); err != nil {
		return err
	}
	if _, err := writer.Run(ctx, change); err != nil {
		return err
	}
	return show(ctx, driver, pool)
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 3 {
		log.Fatal("usage: tmsh-change POOL DESCRIPTION")
	}
	err := run(context.Background(), os.Args[1], os.Args[2])
	native.LogOut()
	var failed *tmsh.TmshError
	if errors.As(err, &failed) {
		log.Fatalf("%s: %v", strings.ToLower(string(failed.Delivery)), failed)
	} else if err != nil {
		log.Fatal(err)
	}
}
