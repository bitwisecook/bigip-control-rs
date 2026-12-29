// SPDX-License-Identifier: MIT

// Command estate examines and rehearses a deployment to many devices.
//
// The program uses files and a simulated estate. It does not connect to a device.
//
//	go run ./estate/estate preview|plan|deploy|rollback|release fixture.json [checkout.scf]
package main

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/application"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
)

func run(args []string) (any, error) {
	if len(args) < 2 {
		return nil, fmt.Errorf("usage: estate preview|plan|deploy|rollback|release fixture.json [checkout.scf]")
	}
	data, err := os.ReadFile(args[1])
	if err != nil {
		return nil, err
	}
	ctx, client := context.Background(), bigip.Client{}

	// A release has the new versions of an application. The library puts its steps in a safe
	// order.
	if args[0] == "release" {
		var release application.Release
		if err := json.Unmarshal(data, &release); err != nil {
			return nil, err
		}
		return application.PlanApplication(ctx, client, release)
	}

	// The other operations use a manifest, which has the objects that each device must have.
	var input estate.RehearsalInput
	if err := json.Unmarshal(data, &input); err != nil {
		return nil, err
	}
	switch args[0] {
	case "plan":
		// Compare the manifest with the state in the file.
		return estate.PreviewEstate(ctx, client, estate.EstateInput{Manifest: input.Manifest, Observed: input.Observed})
	case "preview":
		if len(args) != 3 {
			return nil, fmt.Errorf("preview requires an SCF snapshot")
		}

		// Compare the manifest with a saved configuration. The archive takes the place of the
		// device with the name east.
		snapshot, err := native.File(args[2])
		if err != nil {
			return nil, err
		}
		defer snapshot.Close()
		drivers := native.Drivers{"east": {native.ArchiveDriver{Connection: snapshot}}}
		return drivers.PreviewEstate(ctx, native.Providers{}, input.Manifest)
	case "deploy", "rollback":
		// Rehearse a deployment. For a rollback, the simulated device refuses the last step, thus
		// the library must restore each device.
		mode := estate.TransactionComplete
		if args[0] == "rollback" {
			input.Reject = &input.Manifest.Publication
			mode = estate.TransactionRolledBack
		}
		fixture := estate.FixtureBackend(input)

		// Examine each device before the first write. A blocker tells why the deployment cannot
		// start.
		check, err := estate.CheckDeployment(ctx, client, fixture)
		if err != nil {
			return nil, err
		}
		if !check.Ready {
			return nil, fmt.Errorf("deployment blocked: %v", check.Blockers)
		}

		// Run the deployment. A result with pending steps is not complete.
		result, err := estate.Deploy(ctx, client, fixture)
		if err == nil && (result.Mode != mode || len(result.Pending) != 0) {
			return result, fmt.Errorf("fixture did not reach %s", mode)
		}
		return result, err
	default:
		return nil, fmt.Errorf("unknown operation %q", args[0])
	}
}

func main() {
	log.SetFlags(0)
	result, err := run(os.Args[1:])
	if err != nil {
		log.Fatal(err)
	}
	out := json.NewEncoder(os.Stdout)
	out.SetIndent("", "  ")
	if err := out.Encode(result); err != nil {
		log.Fatal(err)
	}
}
