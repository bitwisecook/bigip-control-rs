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
)

func openDriver() (bigip.ReadDriver, error) {
	host, username, password := os.Getenv("BIGIP_HOST"), os.Getenv("BIGIP_USERNAME"), os.Getenv("BIGIP_PASSWORD")
	driver := bigip.TMSHOverSSH(host, username, password, os.Getenv("BIGIP_KNOWN_HOSTS"))
	setting := cmp.Or(os.Getenv("BIGIP_SSH_PORT"), "22")
	if os.Getenv("BIGIP_TMSH_TRANSPORT") == "rest" {
		driver = bigip.REST(host, username, password)
		verify := host != "127.0.0.1" || os.Getenv("BIGIP_REST_TEST_INSECURE") != "1"
		driver.VerifyTLS = &verify
		setting = cmp.Or(os.Getenv("BIGIP_REST_PORT"), "443")
	}
	port, err := strconv.ParseUint(setting, 10, 16)
	driver.Port = uint16(port)
	return driver, err
}

func show(ctx context.Context, device bigip.Adaptor, pool string) error {
	output, err := device.Tmsh(ctx, bigip.TmshQuery{Component: "ltm pool", Name: pool})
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
	device := (bigip.Client{}).Adaptor("site", driver)
	if err := show(ctx, device, pool); err != nil {
		return err
	}
	change := bigip.TmshCommand{Verb: bigip.TmshModify, Component: "ltm pool", Name: pool,
		Arguments: bigip.TmshWords("description", description)}
	writer := device.TmshWriter()
	// The device finds the errors, and changes nothing.
	if err := writer.Transaction(ctx, bigip.TmshValidate, change); err != nil {
		return err
	}
	if _, err := writer.Run(ctx, change); err != nil {
		return err
	}
	return show(ctx, device, pool)
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 3 {
		log.Fatal("usage: tmsh-change POOL DESCRIPTION")
	}
	err := run(context.Background(), os.Args[1], os.Args[2])
	var failed *bigip.TmshError
	if errors.As(err, &failed) {
		log.Fatalf("%s: %v", strings.ToLower(string(failed.Delivery)), failed)
	} else if err != nil {
		log.Fatal(err)
	}
}
