// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"errors"
	"net/http"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

const rrdUtility = "/mgmt/tm/util/bash"

func memoryWindow() profile.RRDQuery {
	return profile.RRDQuery{
		Dataset:           profile.RRDMemory,
		Start:             time.Unix(1_700_000_000, 0).UTC(),
		End:               time.Unix(1_700_000_110, 0).UTC(),
		ResolutionSeconds: 30,
	}
}

func TestNativeRRDHistory(t *testing.T) {
	for _, changed := range []bool{false, true} {
		name := "owned-result"
		if changed {
			name = "late-member-change"
		}
		t.Run(name, func(t *testing.T) {
			var reads atomic.Int32
			lab := &answering{before: func(request *transport.Request) (*transport.Response, error) {
				switch request.Target {
				case rrdUtility:
					reads.Add(1)
					if request.Method != http.MethodPost || !strings.Contains(string(request.Body),
						"rrdtool fetch /var/rrd/memory AVERAGE --resolution 30 --start 1700000000 --end 1700000110") {
						t.Errorf("unexpected RRD request %s", request)
					}
					return &transport.Response{Status: 200, Body: []byte(`{"kind":"tm:util:bash:runstate","commandResult":"Rtmmused Rtmmmemory\n1700000040: NaN 0\n1700000100: 25.25 90\n\n__bigip_shell_status=0\n"}`)}, nil
				case "/mgmt/tm/cm/device":
					if changed && reads.Load() != 0 {
						return &transport.Response{Status: 200, Body: []byte(`{"items":[{"selfDevice":true,"machineId":"other"}]}`)}, nil
					}
				}
				return nil, nil
			}}
			conn := over(t, lab)
			driver := native.RestDriver{Connection: conn}
			query := memoryWindow()
			sample, err := driver.RRDHistory(context.Background(), native.Providers{}, query)
			if reads.Load() != 1 {
				t.Fatalf("got %d RRD reads, want 1", reads.Load())
			}
			if changed {
				var failure *bigip.Error
				if !errors.As(err, &failure) || failure.Code != "bigip.device.identity-changed" || len(sample.Rows) != 0 {
					t.Fatalf("late member change returned rows or lost its native error: %+v, %v", sample, err)
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			if err := conn.Close(); err != nil {
				t.Fatal(err)
			}
			if sample.Device != (profile.DeviceIdentity{Member: "machineId:lab", Version: "21.1.0.1", Build: "0.0.26"}) ||
				sample.Query != query || sample.ReadStartedAt.UnixMilli() <= 0 ||
				sample.ReadStartedAt.Location() != time.UTC {
				t.Fatalf("wrong retained attribution: %+v", sample)
			}
			if sample.Columns != [2]string{"Rtmmmemory", "Rtmmused"} ||
				sample.ObservedStepSeconds == nil || *sample.ObservedStepSeconds != 60 || len(sample.Rows) != 2 {
				t.Fatalf("wrong retained history: %+v", sample)
			}
			first, second := sample.Rows[0], sample.Rows[1]
			if first.Time != time.Unix(1_700_000_040, 0).UTC() ||
				first.Values[0] == nil || *first.Values[0] != 0 || first.Values[1] != nil ||
				second.Time != time.Unix(1_700_000_100, 0).UTC() ||
				second.Values[0] == nil || *second.Values[0] != 90 ||
				second.Values[1] == nil || *second.Values[1] != 25.25 {
				t.Fatalf("wrong timestamps, values or unknowns: %+v", sample.Rows)
			}
		})
	}
}

func TestNativeRRDHistoryRefusesBeforeDispatch(t *testing.T) {
	var requests atomic.Int32
	driver := native.RestDriver{Connection: over(t, &answering{before: func(*transport.Request) (*transport.Response, error) {
		requests.Add(1)
		return nil, nil
	}})}
	fractional := memoryWindow()
	fractional.Start = fractional.Start.Add(time.Nanosecond)
	if _, err := driver.RRDHistory(context.Background(), native.Providers{}, fractional); !errors.Is(err, bigip.ErrInvalid) {
		t.Errorf("fractional time returned %v", err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := driver.RRDHistory(ctx, native.Providers{}, memoryWindow()); !errors.Is(err, context.Canceled) {
		t.Errorf("cancelled context returned %v", err)
	}
	if requests.Load() != 0 {
		t.Errorf("got %d requests, want zero", requests.Load())
	}
}

func TestNativeRRDHistoryWaitCanBeCancelled(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	release := make(chan struct{})
	var reads atomic.Int32
	driver := native.RestDriver{Connection: over(t, &answering{before: func(request *transport.Request) (*transport.Response, error) {
		if request.Target != rrdUtility {
			return nil, nil
		}
		reads.Add(1)
		cancel()
		<-release
		return nil, errors.New("late utility")
	}})}
	defer close(release)
	if _, err := driver.RRDHistory(ctx, native.Providers{}, memoryWindow()); !errors.Is(err, context.Canceled) {
		t.Errorf("in-flight cancellation returned %v", err)
	}
	if reads.Load() != 1 {
		t.Errorf("got %d utility calls, want 1", reads.Load())
	}
}
