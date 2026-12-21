// SPDX-License-Identifier: MIT

// Command tmsh-change reads the description of a pool through tmsh, and changes
// it.
package main

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"log"
	"os"
	"strconv"
	"strings"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/tmsh"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func openDriver() (transport.ReadDriver, error) {
	host, username, password := os.Getenv("BIGIP_HOST"), os.Getenv("BIGIP_USERNAME"), os.Getenv("BIGIP_PASSWORD")
	driver := transport.TMSHOverSSH(host, username, password, os.Getenv("BIGIP_KNOWN_HOSTS"))
	setting := cmp.Or(os.Getenv("BIGIP_SSH_PORT"), "22")
	if os.Getenv("BIGIP_TMSH_TRANSPORT") == "rest" {
		driver = transport.REST(host, username, password)
		verify := host != "127.0.0.1" || os.Getenv("BIGIP_REST_TEST_INSECURE") != "1"
		driver.VerifyTLS = &verify
		setting = cmp.Or(os.Getenv("BIGIP_REST_PORT"), "443")
	}
	port, err := strconv.ParseUint(setting, 10, 16)
	driver.Port = uint16(port)
	return driver, err
}

func show(ctx context.Context, client bigip.Client, driver transport.ReadDriver, pool string) error {
	output, err := tmsh.Read(ctx, client, driver, tmsh.TmshQuery{Component: "ltm pool", Name: pool})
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
	driver, err := openDriver()
	if err != nil {
		return err
	}
	client := bigip.Client{}
	device := adaptor.New(client, "site", driver)
	if err := show(ctx, client, driver, pool); err != nil {
		return err
	}
	change := tmsh.TmshCommand{Verb: tmsh.TmshModify, Component: "ltm pool", Name: pool,
		Arguments: tmsh.TmshWords("description", description)}
	writer := device.TmshWriter()
	// The device finds the errors, and changes nothing.
	if err := writer.Transaction(ctx, tmsh.TmshValidate, change); err != nil {
		return err
	}
	if _, err := writer.Run(ctx, change); err != nil {
		return err
	}
	return show(ctx, client, driver, pool)
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 3 {
		log.Fatal("usage: tmsh-change POOL DESCRIPTION")
	}
	err := run(context.Background(), os.Args[1], os.Args[2])
	var failed *tmsh.TmshError
	if errors.As(err, &failed) {
		log.Fatalf("%s: %v", strings.ToLower(string(failed.Delivery)), failed)
	} else if err != nil {
		log.Fatal(err)
	}
}
