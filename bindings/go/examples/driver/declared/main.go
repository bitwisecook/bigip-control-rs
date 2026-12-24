// SPDX-License-Identifier: MIT

// Command declared compares a declaration of an application with a device.
//
// The program shows the declared applications that the device has, and the changes
// that a new declaration makes. It changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and
// BIGIP_PASSWORD, then run:
//
//	go run ./driver/declared /Common/shop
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

// shop returns a declaration with one pool. The names of the properties are those of iControl
// REST.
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
		// The code of an error is stable, thus a program can use it. The message is for people.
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

	// Compare two declarations. This step uses only the two values, and does not read the
	// device.
	plan, err := declared.PlanDeclared(ctx, client, shop(application, "before"), shop(application, "after"))
	if err != nil {
		return err
	}

	// Read the version of the device and the names of its applications.
	list, err := driver.DeclaredApplications(ctx, providers)
	if err != nil {
		return err
	}
	fmt.Println(list.Device.Member, list.Device.Version, list.Device.Build)
	for _, path := range list.Applications {
		fmt.Println(path)
	}

	// Read one application. It is nil if the device does not have it, and that is not an error.
	read, err := driver.DeclaredApplication(ctx, providers, application)
	if err != nil {
		return err
	}
	if read.Application != nil {
		for _, resource := range read.Application.Resources {
			fmt.Println(resource.Kind, resource.Path)
		}
	}

	// Show each object that the new declaration changes, with the properties that are different.
	for _, change := range plan.Changes {
		fmt.Println(change.Kind, change.Name, strings.Join(change.Properties, " "))
	}

	// Ask if the device is in the state that the plan starts from. A blocker tells why the plan
	// cannot run.
	check, err := driver.CheckDeclared(ctx, providers, plan)
	if err != nil {
		return err
	}
	fmt.Println("ready", check.Ready)
	for _, blocker := range check.Blockers {
		fmt.Println(blocker.Message)
	}

	// Some properties cannot be compared, for example a secret. A person must examine them.
	if check.Comparison != nil {
		for _, row := range check.Comparison.Unconfirmed {
			fmt.Println(row.Kind, row.Name, row.Property)
		}
	}
	return nil
}
