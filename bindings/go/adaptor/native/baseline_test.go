// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"encoding/json"
	"fmt"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func TestBaselineReadinessPreservesUnknownFlags(t *testing.T) {
	exchange := transport.ExchangeFunc(func(_ context.Context, request *transport.Request) (*transport.Response, error) {
		if request.Method != "GET" || len(request.Body) != 0 {
			t.Errorf("unexpected readiness request: %+v", request)
		}
		var body string
		switch request.Target {
		case "/mgmt/tm/sys/mcp-state":
			body = `{"entries":{"https://localhost/mgmt/tm/sys/mcp-state/0":{"nestedStats":{"entries":{
                "phase":{"description":"running"}
            }}}}}`
		case "/mgmt/tm/sys/ready":
			body = `{"entries":{"https://localhost/mgmt/tm/sys/ready/0":{"nestedStats":{"entries":{
                "configReady":{"description":"yes"},"licenseReady":{"description":"no"}
            }}}}}`
		default:
			t.Errorf("unexpected request: %s", request.Target)
			return &transport.Response{Status: 404}, nil
		}
		return &transport.Response{Status: 200, Body: []byte(body)}, nil
	})
	_, device := open(t, native.Drivers{"east-a": {rest(t)(native.Exchange(exchange, true))}}, native.Providers{})
	report, err := device.BaselineReadiness(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if report.MCPPhase == nil || *report.MCPPhase != "running" || report.Config == nil || !*report.Config {
		t.Fatalf("missing configuration readiness: %+v", report)
	}
	if report.License == nil || *report.License || report.Provision != nil || !report.ConfigurationReady {
		t.Fatalf("unexpected readiness flags: %+v", report)
	}
}

func TestLicenseStatusProjectsTheRunningReport(t *testing.T) {
	exchange := transport.ExchangeFunc(func(_ context.Context, request *transport.Request) (*transport.Response, error) {
		if request.Method != "GET" || request.Target != "/mgmt/tm/sys/license" {
			t.Errorf("unexpected licence request %s %s", request.Method, request.Target)
		}
		return &transport.Response{Status: 200, Body: []byte(`{"entries":{"https://localhost/mgmt/tm/sys/license/0":{
			"nestedStats":{"entries":{"licensedVersion":{"description":"21.1.0"},"registrationKey":{"description":"fixture-registration"}}}
		}}}`)}, nil
	})
	connection, err := native.Exchange(exchange, true)
	if err != nil {
		t.Fatal(err)
	}
	defer connection.Close()
	driver := rest(t)(connection, nil)
	_, device := open(t, native.Drivers{"east-a": {driver}}, native.Providers{})
	report, err := device.LicenseStatus(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if report.LicensedVersion == nil || *report.LicensedVersion != "21.1.0" ||
		report.PlatformID != nil || report.LicenseEndDate != nil || report.ServiceCheckDate != nil {
		t.Fatalf("unexpected licence status: %+v", report)
	}
}

func TestFirstContactFindsTheExplicitExpirationResponse(t *testing.T) {
	exchange := transport.ExchangeFunc(func(_ context.Context, request *transport.Request) (*transport.Response, error) {
		if request.Method != "GET" || request.Target != "/mgmt/tm/sys/version" {
			t.Errorf("unexpected request %s %s", request.Method, request.Target)
		}
		auth := request.Header.Get("Authorization")
		if !strings.HasPrefix(auth, "Basic ") || strings.Contains(fmt.Sprintf("%+v %#v", request, request), auth) {
			t.Error("authorization missing on the wire or exposed in request formatting")
		}
		return &transport.Response{Status: 401, Body: []byte(`{"code":401,"message":"Authentication failed: Password expired. Update password via /mgmt/shared/authz/users."}`)}, nil
	})
	connection, err := native.Exchange(exchange, true)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = connection.Close() })
	account, err := connection.WithAccount("admin")
	if err != nil {
		t.Fatal(err)
	}
	resolver := secret.SecretResolverFunc(func(_ context.Context, lookup secret.SecretLookup) ([]byte, error) {
		if lookup.Location != "bootstrap" {
			return nil, secret.ErrSecretNotFound
		}
		return []byte("dummy-password"), nil
	})
	driver := rest(t)(account, nil)
	_, device := open(t, native.Drivers{"east-a": {driver}}, native.Providers{Secrets: resolver})
	report, err := device.FirstContact(context.Background(), secret.SecretToken{Secret: "bootstrap"})
	if err != nil {
		t.Fatal(err)
	}
	if report.State != "expired" || report.HTTPStatus != 401 {
		t.Fatalf("unexpected first contact report: %+v", report)
	}
	draft, err := device.FirstContactPassword(
		secret.SecretToken{Secret: "bootstrap", Version: "v1"},
		secret.SecretToken{Secret: "replacement", Version: "v2"},
		"rotate",
	)
	if err != nil {
		t.Fatal(err)
	}
	defer draft.Close()
	preview, err := draft.Preview()
	if err != nil {
		t.Fatal(err)
	}
	if !preview.Ready() {
		t.Fatalf("first-contact draft could not be previewed")
	}

}

func TestEstateConfigSyncKeepsExactConvergedEvidenceInTheJournal(t *testing.T) {
	connection := func(local string) *native.Connection {
		exchange := transport.ExchangeFunc(func(_ context.Context, request *transport.Request) (*transport.Response, error) {
			if request.Method != "POST" || request.Target != "/mgmt/tm/util/bash" ||
				!strings.Contains(string(request.Body), "run util bash") {
				return nil, fmt.Errorf("unexpected ConfigSync exchange: %s %s", request.Method, request.Target)
			}
			const revision = `{"originator":"/Common/a","id":9,"device_data_id":7,"timestamp":7721504115610505324}`
			output := fmt.Sprintf(`{"groups":"cm device-group Common/pair {\n devices {\n Common/a { }\n Common/b { }\n }\n}",
"devices":"cm device Common/%s {\n self-device true\n}\n","rows":[
{"group":"/Common/pair","device":"/Common/a","revision":%s},
{"group":"/Common/pair","device":"/Common/b","revision":%s}]}`, local, revision, revision)
			body, err := json.Marshal(map[string]string{
				"kind": "tm:util:bash:runstate", "commandResult": output + "\n\n__bigip_shell_status=0\n\n__bigip_shell_status=0\n",
			})
			return &transport.Response{Status: 200, Body: body}, err
		})
		rest, err := native.Exchange(exchange, true)
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { rest.Close() })
		tmsh, err := native.ShellOverREST(rest)
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { tmsh.Close() })
		return tmsh
	}

	ctx := context.Background()
	adaptor, err := native.Open(ctx, native.Drivers{
		"a": {native.TmshDriver{Connection: connection("a")}},
		"b": {native.TmshDriver{Connection: connection("b")}},
	}, native.Providers{Journal: t.TempDir()})
	if err != nil {
		t.Fatal(err)
	}
	defer adaptor.Close()
	estate, err := adaptor.Estate()
	if err != nil {
		t.Fatal(err)
	}
	defer estate.Close()
	revision := native.ConfigSyncRevision{
		Originator: "/Common/a", ID: 9, DeviceDataID: 7, Timestamp: 7721504115610505324,
	}
	intent := native.ConfigSyncIntent{
		Writer: "a",
		Previous: native.ConfigSyncRevision{
			Originator: "/Common/a", ID: 8, DeviceDataID: 7, Timestamp: 7721504115610505323,
		},
		Target: native.ConfigSyncTarget{
			Group: "/Common/pair", Peers: map[string]string{"a": "/Common/a", "b": "/Common/b"}, Expected: revision,
		},
	}
	missing, err := estate.ConfigSyncStatus(ctx, "run")
	if err != nil || missing != nil {
		t.Fatalf("new request: %+v, %v", missing, err)
	}
	preview, err := estate.PreviewConfigSync(ctx, intent)
	if err != nil || preview.Ready || !preview.Evidence.Converged {
		t.Fatalf("satisfied preview: %+v, %v", preview, err)
	}
	result, err := estate.ApplyConfigSync(ctx, "run", intent, false)
	if err != nil || result.State != "satisfied" || result.Acknowledged {
		t.Fatalf("satisfied without a push: %+v, %v", result, err)
	}
	reopened, err := estate.ConfigSyncStatus(ctx, "run")
	if err != nil || reopened == nil || reopened.Evidence == nil || reopened.ID != result.ID || reopened.Evidence.Expected != revision {
		t.Fatalf("readback: %+v, %v", reopened, err)
	}
}

func TestDeclaredWorkloadCreatesAndRetiresThroughTheJournal(t *testing.T) {
	const collection = "/mgmt/shared/declarative/app-service"
	var posts, deletes atomic.Int32
	exchange := transport.ExchangeFunc(func(_ context.Context, request *transport.Request) (*transport.Response, error) {
		reply := func(status int, body string) (*transport.Response, error) {
			return &transport.Response{Status: status, Body: []byte(body)}, nil
		}
		switch {
		case request.Method == "GET" && request.Target == "/mgmt/tm/sys/version":
			return reply(200, `{"entries":{"version":{"nestedStats":{"entries":{
				"Version":{"description":"21.1.0.4"},"Build":{"description":"0.0.3"}
			}}}}}`)
		case request.Method == "GET" && request.Target == "/mgmt/tm/cm/device":
			return reply(200, `{"items":[{"selfDevice":true,"machineId":"fixture"}]}`)
		case request.Method == "GET" && request.Target == "/mgmt/tm/sys/folder/~P":
			return reply(200, `{"fullPath":"/P"}`)
		case request.Method == "GET" && strings.HasPrefix(request.Target, "/mgmt/tm/sys/folder/~Common~appsvcs"):
			return reply(404, `{"code":404}`) // The device has no AS3.
		case request.Method == "GET" && request.Target == collection:
			return reply(200, "[]")
		case request.Method == "GET" && request.Target == collection+"/~P~shop":
			if posts.Load() == 0 || deletes.Load() != 0 {
				return reply(404, `{"code":404}`)
			}
			return reply(200, `{"partition":"P","name":"/P/shop","resources":[
				{"kind":"tm:ltm:pool","properties":{"name":"web","fullPath":"/P/shop/web"}}
			]}`)
		case request.Method == "POST" && request.Target == collection:
			posts.Add(1)
			return reply(200, "{}")
		case request.Method == "DELETE" && request.Target == collection+"/~P~shop" && len(request.Body) == 0:
			deletes.Add(1)
			return reply(200, "{}")
		default:
			return nil, fmt.Errorf("unexpected request %s %s", request.Method, request.Target)
		}
	})
	adaptor, device := open(t, native.Drivers{
		"east-a": {rest(t)(native.Exchange(exchange, true))},
	}, native.Providers{Journal: t.TempDir()})
	ctx := context.Background()
	tx, err := device.DeclaredWorkload([]byte(`{"partition":"P","name":"shop","resources":[
		{"kind":"tm:ltm:pool","properties":{"name":"web"}}
	]}`), "shop", "create")
	if err != nil {
		t.Fatal(err)
	}
	defer tx.Close()
	if err := tx.Load(ctx); err != nil {
		t.Fatal(err)
	}
	preview, err := tx.Preview()
	if err != nil {
		t.Fatal(err)
	}
	if !preview.Ready() || posts.Load() != 0 {
		t.Fatalf("preview = %s, POSTs = %d", preview.JSON(), posts.Load())
	}
	outcome, err := tx.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer outcome.Close()
	if !outcome.Committed() || posts.Load() != 1 {
		t.Fatalf("committed = %t, POSTs = %d", outcome.Committed(), posts.Load())
	}
	run, err := adaptor.RunForRequest(ctx, "create")
	if err != nil {
		t.Fatal(err)
	}
	defer run.Close()
	committed := outcome.Run()
	defer committed.Close()
	if run.ID() != committed.ID() {
		t.Fatalf("journal run = %s, outcome run = %s", run.ID(), committed.ID())
	}

	retirement, err := device.DeclaredRetirement("/P/shop", "shop", "retire")
	if err != nil {
		t.Fatal(err)
	}
	defer retirement.Close()
	if err := retirement.Load(ctx); err != nil {
		t.Fatal(err)
	}
	preview, err = retirement.Preview()
	if err != nil {
		t.Fatal(err)
	}
	if len(preview.Irreversible()) != 1 || deletes.Load() != 0 {
		t.Fatalf("retirement preview = %s, DELETEs = %d", preview.JSON(), deletes.Load())
	}
	_, err = retirement.Commit(ctx)
	expectCode(t, err, "bigip.qualify.irreversible")
	if err := retirement.AcceptIrreversible(); err != nil {
		t.Fatal(err)
	}
	retired, err := retirement.Commit(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer retired.Close()
	if !retired.Committed() || deletes.Load() != 1 {
		t.Fatalf("retired = %t, DELETEs = %d", retired.Committed(), deletes.Load())
	}
	retirementRun, err := adaptor.RunForRequest(ctx, "retire")
	if err != nil {
		t.Fatal(err)
	}
	defer retirementRun.Close()
	outcomeRun := retired.Run()
	defer outcomeRun.Close()
	if retirementRun.ID() != outcomeRun.ID() {
		t.Fatalf("journal run = %s, outcome run = %s", retirementRun.ID(), outcomeRun.ID())
	}
}
