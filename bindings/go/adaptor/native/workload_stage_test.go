// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

const placedWorkload = `
version: 1
application: checkout
owner: payments
components:
  primary: {kind: ltm/pool, role: primary, name: /P/east-pool}
  secondary: {kind: ltm/pool, role: secondary, name: /P/west-pool}
`

func TestWorkloadStageRecoversOnlyItsMatchingIntent(t *testing.T) {
	ctx := context.Background()
	east, west := fixture(t), fixture(t)
	var awaitingSwitch atomic.Bool
	eastExchange := transport.ExchangeFunc(func(ctx context.Context, request *transport.Request) (*transport.Response, error) {
		reply, err := east.Send(ctx, request)
		if err != nil {
			return nil, err
		}
		if request.Method == "POST" && request.Target == "/mgmt/tm/ltm/pool" && bytes.Contains(request.Body, []byte("east-pool")) {
			awaitingSwitch.Store(true)
		}
		if request.Method == "PATCH" && strings.HasPrefix(request.Target, "/mgmt/tm/transaction/") &&
			awaitingSwitch.CompareAndSwap(true, false) {
			return nil, fmt.Errorf("fixture lost the switch reply")
		}
		return reply, nil
	})
	drivers := native.Drivers{
		"east-a": {rest(t)(native.Exchange(eastExchange, true))},
		"west-a": {rest(t)(native.Fixture(west))},
	}
	providers := native.Providers{Journal: t.TempDir()}
	first, _ := open(t, drivers, providers)
	coordinator, err := first.Estate()
	if err != nil {
		t.Fatal(err)
	}
	defer coordinator.Close()
	options := native.WorkloadStageOptions{
		Release: "release-1", Stage: "fleet", Authorities: []string{"east-a", "west-a"},
		Document: []byte(placedWorkload), Placement: map[string]string{"primary": "east-a", "secondary": "west-a"},
		Scope: "fixture endpoints", Policy: "hold",
	}
	stage, err := coordinator.WorkloadStage(options)
	if err != nil {
		t.Fatal(err)
	}
	defer stage.Close()
	if groups, err := stage.PreviewConfigSync(ctx); err != nil || len(groups) != 0 {
		t.Fatalf("stage without a ConfigSync participant reported %+v: %v", groups, err)
	}
	preview, err := stage.Preview(ctx)
	if err != nil || !bytes.Contains(preview, []byte("/P/east-pool")) || !bytes.Contains(preview, []byte("/P/west-pool")) {
		t.Fatalf("preview %s: %v", preview, err)
	}
	var review struct {
		Approval string `json:"approval"`
	}
	if err := json.Unmarshal(preview, &review); err != nil || review.Approval == "" {
		t.Fatalf("the stage has no approval: %v", err)
	}
	if _, err := stage.CommitApproved(ctx, review.Approval); err == nil {
		t.Fatal("expected a lost reply")
	}
	eastCount, westCount := east.Commits(), west.Commits()

	second, _ := open(t, drivers, providers)
	reopened, err := second.Estate()
	if err != nil {
		t.Fatal(err)
	}
	defer reopened.Close()
	recovered, err := reopened.WorkloadStage(options)
	if err != nil {
		t.Fatal(err)
	}
	defer recovered.Close()
	status, err := recovered.Status()
	if err != nil || status == nil || status.ID != stage.ID() || status.State != "decided" || status.Approval != review.Approval {
		t.Fatalf("stage status %+v: %v", status, err)
	}
	rebound := options
	rebound.Scope = "different fixture endpoints"
	wrong, err := reopened.WorkloadStage(rebound)
	if err != nil {
		t.Fatal(err)
	}
	defer wrong.Close()
	_, err = wrong.Recover(ctx)
	expectCode(t, err, "bigip.request.reused")
	withGroup := options
	withGroup.ConfigSync = []native.WorkloadStageSyncGroup{{
		Writer: "east-a",
		Before: native.ConfigSyncTarget{
			Group: "/Common/control-ha",
			Peers: map[string]string{"east-a": "/Common/writer", "standby-a": "/Common/receiver"},
		},
		TrafficGroup: "/Common/traffic-group-1",
	}}
	_, err = reopened.WorkloadStage(withGroup)
	expectCode(t, err, "bigip.preview.irreversible")
	withGroup.ConfigSync[0].AcceptReceivingSave = true
	groupStage, err := reopened.WorkloadStage(withGroup)
	if err != nil {
		t.Fatal(err)
	}
	defer groupStage.Close()
	_, err = groupStage.Status()
	expectCode(t, err, "bigip.request.reused")
	status, err = recovered.Recover(ctx)
	if err != nil || status == nil || status.State != "committed" {
		t.Fatalf("recovered %+v: %v", status, err)
	}
	if east.Commits() != eastCount || west.Commits() != westCount+1 {
		t.Fatalf("unexpected commits after recovery: east %d, west %d", east.Commits(), west.Commits())
	}
}
