// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"os"
	"strconv"
	"strings"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/declared"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func shop(application model.ObjectPath, description string) *declared.Declaration {
	return &declared.Declaration{Application: application, Resources: []declared.DeclaredResource{{
		Kind: "tm:ltm:pool",
		Properties: map[string]any{
			"name":        "web",
			"description": description,
			"members":     []map[string]string{{"name": "192.0.2.10:80"}},
		},
	}}}
}

func main() {
	log.SetFlags(0)
	if len(os.Args) < 2 {
		log.Fatal("usage: declared APPLICATION [--apply]")
	}
	if err := run(model.ObjectPath(os.Args[1]), len(os.Args) > 2 && os.Args[2] == "--apply"); err != nil {
		var rejected *bigip.APIError
		if errors.As(err, &rejected) {
			log.Fatalf("%s: %s", rejected.Code, rejected.Message)
		}
		log.Fatal(err)
	}
}

func run(application model.ObjectPath, apply bool) error {
	host := os.Getenv("BIGIP_HOST")
	driver := transport.REST(host, os.Getenv("BIGIP_USERNAME"), os.Getenv("BIGIP_PASSWORD"))
	if setting := os.Getenv("BIGIP_REST_PORT"); setting != "" {
		port, err := strconv.ParseUint(setting, 10, 16)
		if err != nil {
			return err
		}
		driver.Port = uint16(port)
	}
	verify := host != "127.0.0.1" || os.Getenv("BIGIP_REST_TEST_INSECURE") != "1"
	driver.VerifyTLS = &verify

	ctx, client := context.Background(), bigip.Client{}
	device := adaptor.New(client, "site", driver)
	plan, err := declared.PlanDeclared(ctx, client, shop(application, "before"), shop(application, "after"))
	if err != nil {
		return err
	}
	if apply {
		applied, err := device.ApplyDeclared(ctx, plan, declared.DeclaredApplyOptions{OnlyWriter: true})
		if err != nil {
			return err
		}
		fmt.Println(applied.Application, applied.Action)
		return nil
	}

	list, err := device.DeclaredApplications(ctx)
	if err != nil {
		return err
	}
	fmt.Println(list.Device.Member, list.Device.Version, list.Device.Build)
	for _, path := range list.Applications {
		fmt.Println(path)
	}
	read, err := device.DeclaredApplication(ctx, application)
	if err != nil {
		return err
	}
	if read.Application != nil {
		for _, resource := range read.Application.Resources {
			fmt.Println(resource.Kind, resource.Path)
		}
	}
	for _, change := range plan.Changes {
		fmt.Println(change.Kind, change.Name, strings.Join(change.Properties, " "))
	}
	check, err := device.CheckDeclared(ctx, plan)
	if err != nil {
		return err
	}
	fmt.Println("ready", check.Ready)
	for _, blocker := range check.Blockers {
		fmt.Println(blocker.Message)
	}
	if check.Comparison != nil {
		for _, row := range check.Comparison.Unconfirmed {
			fmt.Println(row.Kind, row.Name, row.Property)
		}
	}
	return nil
}
