// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/application"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/estate"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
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
	if args[0] == "release" {
		var release application.Release
		if err := json.Unmarshal(data, &release); err != nil {
			return nil, err
		}
		return application.PlanApplication(ctx, client, release)
	}
	var input estate.RehearsalInput
	if err := json.Unmarshal(data, &input); err != nil {
		return nil, err
	}
	switch args[0] {
	case "plan":
		return estate.PreviewEstate(ctx, client, estate.EstateInput{Manifest: input.Manifest, Observed: input.Observed})
	case "preview":
		if len(args) != 3 {
			return nil, fmt.Errorf("preview requires an SCF snapshot")
		}
		return estate.PreviewEstateWithDrivers(ctx, client, estate.ConnectedEstateInput{
			Manifest: input.Manifest,
			Drivers: map[string]transport.ReadDriver{
				"east": {Kind: transport.ArchiveDriver, Format: "scf", Path: args[2]},
			},
		})
	case "deploy", "rollback":
		mode := estate.TransactionComplete
		if args[0] == "rollback" {
			input.Reject = &input.Manifest.Publication
			mode = estate.TransactionRolledBack
		}
		estate := estate.New(client, estate.FixtureBackend(input))
		check, err := estate.Check(ctx)
		if err != nil {
			return nil, err
		}
		if !check.Ready {
			return nil, fmt.Errorf("deployment blocked: %v", check.Blockers)
		}
		result, err := estate.Deploy(ctx)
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
