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

// loseSwitchReply answers for a device, and loses the reply of the switch that
// follows the creation of east-pool.
func loseSwitchReply(device *native.FixtureDevice) transport.Exchange {
	var awaitingSwitch atomic.Bool
	return transport.ExchangeFunc(func(ctx context.Context, request *transport.Request) (*transport.Response, error) {
		reply, err := device.Send(ctx, request)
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
}

func TestEstateWithServingPathsOpensWithoutWrites(t *testing.T) {
	ctx := context.Background()
	device := fixture(t)
	adaptor, _ := open(t, native.Drivers{
		"east-a": {rest(t)(native.Fixture(device))},
	}, native.Providers{})
	paths := []native.EstateServingPath{{
		Name: "checkout", DNS: "east-a", WideIP: "/P/checkout.example",
		Cohorts: [2]native.EstateCohort{
			{Pool: "/P/blue", Listeners: []native.EstateListener{{Authority: "east-a", VirtualServer: "/P/blue"}}},
			{Pool: "/P/green", Listeners: []native.EstateListener{{Authority: "east-a", VirtualServer: "/P/green"}}},
		},
	}}
	estate, err := adaptor.EstateWithServingPaths(paths)
	if err != nil {
		t.Fatal(err)
	}
	defer estate.Close()
	_, err = estate.StageStatus(ctx, "unknown-stage")
	expectCode(t, err, "bigip.estate.not-found")
	recovered, err := estate.Recover(ctx)
	if err != nil || len(recovered) != 0 || device.Writes() != 0 {
		t.Fatalf("empty recovery changed the device: %+v, %v", recovered, err)
	}
	paths[0].Cohorts[1].Pool = paths[0].Cohorts[0].Pool
	_, err = adaptor.EstateWithServingPaths(paths)
	expectCode(t, err, "bigip.c.argument")
}

func TestEstateStageStopsBeforeDecisionOrCommits(t *testing.T) {
	ctx := context.Background()
	device := fixture(t)
	adaptor, east := open(t, native.Drivers{
		"east-a": {rest(t)(native.Fixture(device))},
	}, native.Providers{Journal: t.TempDir()})
	estate, err := adaptor.Estate()
	if err != nil {
		t.Fatal(err)
	}
	defer estate.Close()
	for _, name := range []string{"stop", "apply"} {
		baselineRatio := ratio(t, device, web1)
		stage, err := estate.Stage(native.EstateStageOptions{
			Release: "checkout", Stage: name, Authorities: []string{"east-a"},
		})
		if err != nil {
			t.Fatal(err)
		}
		defer stage.Close()
		draft, err := east.Transaction("draft-" + name)
		if err != nil {
			t.Fatal(err)
		}
		defer draft.Close()
		pool, err := east.Key("ltm/pool", pool)
		if err != nil {
			t.Fatal(err)
		}
		if err := draft.Set(pool, []string{"members", web1, "ratio"}, native.Integer(6)); err != nil {
			t.Fatal(err)
		}
		if err := stage.UseDraft(draft); err != nil {
			t.Fatal(err)
		}
		preview, err := stage.Preview(ctx)
		if err != nil || preview.Guarantee.Kind != native.EstateMixedVersions || len(preview.Participants) != 1 ||
			preview.Participants[0].Name != "east-a" || len(preview.Participants[0].Preview.Blockers) != 0 {
			t.Fatalf("stage preview %+v: %v", preview, err)
		}
		prepared, err := stage.Prepare(ctx)
		if err != nil {
			t.Fatal(err)
		}
		defer prepared.Close()
		preparedCommits := device.Commits()
		if got := ratio(t, device, web1); got != baselineRatio {
			t.Fatalf("prepare changed member ratio to %d, want %d", got, baselineRatio)
		}
		current, err := estate.StageStatus(ctx, prepared.ID())
		if err != nil || current == nil || current.ID != stage.ID() || current.Decided || current.State != "prepared" {
			t.Fatalf("prepared stage %+v: %v", current, err)
		}
		if name == "stop" {
			stopped, err := prepared.Stop(ctx)
			gotRatio, locks := ratio(t, device, web1), device.Locks()
			if err != nil || stopped.State != "aborted" || stopped.Decided || gotRatio != baselineRatio || locks != 0 {
				t.Fatalf("stopped stage %+v: %v (ratio %d, want %d; locks %d)", stopped, err, gotRatio, baselineRatio, locks)
			}
		} else {
			outcomes, err := prepared.Commit(ctx)
			// Prepare and stop can commit lock bookkeeping without changing the pool.
			gotRatio, commits, locks := ratio(t, device, web1), device.Commits()-preparedCommits, device.Locks()
			if err != nil || len(outcomes) != 1 || outcomes[0].Name != "east-a" || outcomes[0].Run == "" ||
				!outcomes[0].Committed || commits != 1 || gotRatio != 6 || locks != 0 {
				t.Fatalf("stage outcomes %+v: %v (ratio %d, commits after prepare %d, locks %d)", outcomes, err, gotRatio, commits, locks)
			}
		}
	}
}

func TestWorkloadStageRecoversOnlyItsMatchingIntent(t *testing.T) {
	ctx := context.Background()
	east, west := fixture(t), fixture(t)
	drivers := native.Drivers{
		"east-a": {rest(t)(native.Exchange(loseSwitchReply(east), true))},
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
	if result, err := stage.CommitApprovedTyped(ctx, review.Approval); result != nil || err == nil {
		t.Fatalf("expected a lost reply, got %+v: %v", result, err)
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
	journalStatus, err := reopened.StageStatus(ctx, stage.ID())
	if err != nil || journalStatus == nil || journalStatus.Approval != status.Approval || journalStatus.State != status.State {
		t.Fatalf("journal status %+v: %v", journalStatus, err)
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

func TestAPersonEndsAStageThatStaysDecided(t *testing.T) {
	ctx := context.Background()
	east, west := fixture(t), fixture(t)
	var westPools atomic.Int32
	westExchange := transport.ExchangeFunc(func(ctx context.Context, request *transport.Request) (*transport.Response, error) {
		if request.Method == "POST" && request.Target == "/mgmt/tm/ltm/pool" {
			westPools.Add(1)
		}
		return west.Send(ctx, request)
	})
	drivers := native.Drivers{
		"east-a": {rest(t)(native.Exchange(loseSwitchReply(east), true))},
		"west-a": {rest(t)(native.Exchange(westExchange, true))},
	}
	adaptor, _ := open(t, drivers, native.Providers{Journal: t.TempDir()})
	estate, err := adaptor.Estate()
	if err != nil {
		t.Fatal(err)
	}
	defer estate.Close()
	stage, err := estate.WorkloadStage(native.WorkloadStageOptions{
		Release: "release-2", Stage: "fleet", Authorities: []string{"east-a", "west-a"},
		Document: []byte(placedWorkload), Placement: map[string]string{"primary": "east-a", "secondary": "west-a"},
		Scope: "fixture endpoints", Policy: "hold",
	})
	if err != nil {
		t.Fatal(err)
	}
	defer stage.Close()
	if _, err := stage.Commit(ctx); err == nil {
		t.Fatal("expected a lost reply")
	}
	// The switch of east has no known result yet.
	_, err = estate.CloseStage(ctx, stage.ID(), "dana", "keep the pool")
	expectCode(t, err, "bigip.lock.held")
	// This settles the run of east, and leaves the stage as it is.
	if _, err := adaptor.Recover(ctx); err != nil {
		t.Fatal(err)
	}
	status, err := stage.Status()
	if err != nil || status.State != "decided" || status.Closed != nil {
		t.Fatalf("stage status %+v: %v", status, err)
	}
	status, err = estate.CloseStage(ctx, stage.ID(), "dana", "keep the pool")
	if err != nil || status.State != "partial" || status.Closed == nil {
		t.Fatalf("closed status %+v: %v", status, err)
	}
	if status.Closed.Actor != "dana" || status.Closed.Reason != "keep the pool" || status.Closed.At == 0 {
		t.Fatalf("closure %+v", status.Closed)
	}
	if westPools.Load() != 0 || west.Locks() != 0 {
		t.Fatalf("west got %d pools and keeps %d locks", westPools.Load(), west.Locks())
	}
	_, err = estate.CloseStage(ctx, stage.ID(), " ", "keep the pool")
	expectCode(t, err, "bigip.estate.violations")
}
