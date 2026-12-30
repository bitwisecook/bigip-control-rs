// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

import (
	"bytes"
	"errors"
	"sync"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
)

func TestLogReaderKeepsScopeAndFraming(t *testing.T) {
	origin := LogOrigin{
		Source: LogAudit, Authority: "site", Member: "machineId:lab",
		Version: "21.1.0.4", Build: "0.0.3",
	}
	reader, err := NewLogReader(origin)
	if err != nil {
		t.Fatal(err)
	}
	defer reader.Close()
	at := time.Unix(100, 123456789)
	line := []byte("Dec 28 04:14:30 other-host notice tmsh[4]: 01420002:5: AUDIT - pid=4 status=[Command OK] cmd_data=modify ltm pool /Common/backend description never-retained\n")
	split := len(line) / 2
	batch, err := reader.Push(line[:split], at)
	if err != nil || len(batch.Evidence) != 0 {
		t.Fatalf("partial feed: %+v, %v", batch, err)
	}
	if _, err := reader.Push(bytes.Repeat([]byte{'x'}, 16385), at); err == nil {
		t.Fatal("oversized chunk was admitted")
	}
	if _, err := reader.Push(line[split:], time.Unix(-1, 0)); err == nil {
		t.Fatal("pre-epoch receipt time was admitted")
	}
	batch, err = reader.Push(line[split:], at)
	if err != nil {
		t.Fatal(err)
	}
	reader.Close()
	if batch.Origin != origin || !batch.ReceivedAt.Equal(at.Truncate(time.Millisecond)) {
		t.Fatalf("wrong origin or time: %+v", batch)
	}
	if len(batch.Evidence) != 1 || batch.Evidence[0] != (LogEvidence{
		Kind: LogModified, Code: "01420002", Pool: "/Common/backend",
	}) {
		t.Fatalf("wrong audit evidence: %+v", batch.Evidence)
	}
	_, err = reader.Push(line, at)
	var problem *bigip.Error
	if !errors.As(err, &problem) || problem.Code != "bigip.go.closed" {
		t.Fatalf("closed feed: %v", err)
	}
}

func TestLogReaderReportsGapsAndClosesSharedState(t *testing.T) {
	reader, err := NewLogReader(LogOrigin{
		Source: LogLTM, Authority: "site", Member: "machineId:lab",
		Version: "21.1.0.4", Build: "0.0.3",
	})
	if err != nil {
		t.Fatal(err)
	}
	defer reader.Close()
	now := time.Unix(200, 0)
	line := []byte("Dec 24 03:55:37 other-host notice mcpd[20903]: 01070638:5: Pool /Common/backend member 192.0.2.20:443 monitor status down.\n")
	split := bytes.Index(line, []byte("01070638"))
	if partial, err := reader.Push(line[:split], now); err != nil || len(partial.Evidence) != 0 {
		t.Fatalf("partial feed: %+v, %v", partial, err)
	}
	gap, err := reader.Interrupted(now)
	if err != nil || len(gap.Evidence) != 1 || gap.Evidence[0] != (LogEvidence{Kind: LogInterrupted}) {
		t.Fatalf("interruption: %+v, %v", gap, err)
	}
	if tail, err := reader.Push(line[split:], now); err != nil || len(tail.Evidence) != 0 {
		t.Fatalf("partial record survived interruption: %+v, %v", tail, err)
	}
	if partial, err := reader.Push(bytes.Repeat([]byte{'x'}, 16384), now); err != nil || len(partial.Evidence) != 0 {
		t.Fatalf("boundary: %+v, %v", partial, err)
	}
	gap, err = reader.Push([]byte("x\n"), now)
	if err != nil || len(gap.Evidence) != 1 || gap.Evidence[0] != (LogEvidence{Kind: LogOversizeFrame}) {
		t.Fatalf("oversized record: %+v, %v", gap, err)
	}
	batch, err := reader.Push(line, now)
	if err != nil || len(batch.Evidence) != 1 || batch.Evidence[0] != (LogEvidence{
		Kind: LogMonitorDown, Code: "01070638", Pool: "/Common/backend", Member: "192.0.2.20:443",
	}) {
		t.Fatalf("recovered LTM input: %+v, %v", batch, err)
	}

	alias := *reader
	var group sync.WaitGroup
	group.Add(2)
	go func() {
		defer group.Done()
		_, err := reader.Push(line, now)
		var problem *bigip.Error
		if err != nil && (!errors.As(err, &problem) || problem.Code != "bigip.go.closed") {
			t.Errorf("feed during close: %v", err)
		}
	}()
	go func() {
		defer group.Done()
		alias.Close()
	}()
	group.Wait()
	if _, err := reader.Interrupted(now); err == nil {
		t.Fatal("original handle survived close of alias")
	}
}
