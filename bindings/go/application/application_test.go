// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package application_test

import (
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/application"
)

func TestTypedOperationsWithBridge(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to replay fixtures")
	}
	read := func(path string) []byte {
		t.Helper()
		data, err := os.ReadFile(filepath.Join("..", "..", "..", path))
		if err != nil {
			t.Fatal(err)
		}
		return data
	}
	client := bigip.Client{Executable: bridge}
	ctx := context.Background()

	var release application.Release
	if err := json.Unmarshal(read("fixtures/estate/checkout-two-site-release.json"), &release); err != nil {
		t.Fatal(err)
	}
	plan, err := application.PlanApplication(ctx, client, release)
	if err != nil || plan.Application != "checkout" || len(plan.Stages) != 2 || !plan.Stages[1].Promotion {
		t.Fatalf("release plan = %+v, %v", plan, err)
	}

	weights := plan.Stages[0].Allocations["east"].After
	if len(weights) != 2 || weights[1].BasisPoints != 500 || weights[1].Target.Path().Name() != "checkout-green" {
		t.Fatalf("unexpected east canary allocation: %+v", weights)
	}
}
