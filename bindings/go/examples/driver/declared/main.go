// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"os"
	"strings"

	"example.org/bigip-layers/connect"
	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/declared"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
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
	if len(os.Args) != 2 {
		log.Fatal("usage: declared APPLICATION")
	}
	if err := run(model.ObjectPath(os.Args[1])); err != nil {
		var rejected *bigip.APIError
		if errors.As(err, &rejected) {
			log.Fatalf("%s: %s", rejected.Code, rejected.Message)
		}
		log.Fatal(err)
	}
}

func run(application model.ObjectPath) error {
	driver, err := connect.REST()
	if err != nil {
		return err
	}
	defer native.LogOut()
	ctx, client, providers := context.Background(), bigip.Client{}, connect.Providers()
	plan, err := declared.PlanDeclared(ctx, client, shop(application, "before"), shop(application, "after"))
	if err != nil {
		return err
	}

	list, err := driver.DeclaredApplications(ctx, providers)
	if err != nil {
		return err
	}
	fmt.Println(list.Device.Member, list.Device.Version, list.Device.Build)
	for _, path := range list.Applications {
		fmt.Println(path)
	}
	read, err := driver.DeclaredApplication(ctx, providers, application)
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
	check, err := driver.CheckDeclared(ctx, providers, plan)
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
