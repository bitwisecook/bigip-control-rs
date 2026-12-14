// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/wrapper/go"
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
		var release bigip.Release
		if err := json.Unmarshal(data, &release); err != nil {
			return nil, err
		}
		return client.PlanApplication(ctx, release)
	}
	var input bigip.RehearsalInput
	if err := json.Unmarshal(data, &input); err != nil {
		return nil, err
	}
	switch args[0] {
	case "plan":
		return client.PreviewEstate(ctx, bigip.EstateInput{Manifest: input.Manifest, Observed: input.Observed})
	case "preview":
		if len(args) != 3 {
			return nil, fmt.Errorf("preview requires an SCF snapshot")
		}
		return client.PreviewEstateWithDrivers(ctx, bigip.ConnectedEstateInput{
			Manifest: input.Manifest,
			Drivers: map[string]bigip.ReadDriver{
				"east": {Kind: bigip.ArchiveDriver, Format: "scf", Path: args[2]},
			},
		})
	case "deploy", "rollback":
		mode := bigip.TransactionComplete
		if args[0] == "rollback" {
			input.Reject = &input.Manifest.Publication
			mode = bigip.TransactionRolledBack
		}
		target := bigip.FixtureBackend(input)
		check, err := client.CheckDeployment(ctx, target)
		if err != nil {
			return nil, err
		}
		if !check.Ready {
			return nil, fmt.Errorf("deployment blocked: %v", check.Blockers)
		}
		result, err := client.Deploy(ctx, target)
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
