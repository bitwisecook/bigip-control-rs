// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/declared"
	raw "github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/tmsh"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

const (
	password = "sentinel-hunter2"
	version  = `{"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}`
)

// answering is an exchange that answers for the device of a raw request.
type answering struct {
	before func(*transport.Request) (*transport.Response, error)
	lock   sync.Mutex
}

func (device *answering) Send(_ context.Context, request *transport.Request) (*transport.Response, error) {
	device.lock.Lock()
	defer device.lock.Unlock()
	if device.before != nil {
		if response, err := device.before(request); response != nil || err != nil {
			return response, err
		}
	}
	header := http.Header{"Content-Type": {"application/json"}, "Set-Cookie": {"a=1", "b=\xe9"}}
	switch request.Target {
	case "/mgmt/tm/sys/version":
		return &transport.Response{Status: 200, Header: header, Body: []byte(version)}, nil
	case "/mgmt/tm/cm/device":
		return &transport.Response{Status: 200, Header: header, Body: []byte(`{"items":[{"selfDevice":true,"machineId":"lab"}]}`)}, nil
	}
	return &transport.Response{Status: 404, Header: header, Body: []byte(`{"code":404,"message":"The requested object was not found."}`)}, nil
}

func over(t *testing.T, device *answering) *native.Connection {
	t.Helper()
	return connection(t)(native.Exchange(device, true)) // the device is in this process
}

func readVersion(ctx context.Context, driver native.RestDriver) (raw.Response, error) {
	return driver.Inspect(ctx, native.Providers{}, raw.RESTInspection{Route: "/mgmt/tm/sys/version"})
}

func checkText(t *testing.T, err error) {
	t.Helper()
	if err == nil {
		t.Fatal("expected an error")
	}
	if text := fmt.Sprintf("%v %+v", err, err); strings.Contains(text, "sentinel") {
		t.Fatalf("the error has the text of the transport: %s", text)
	}
}

func TestRawReads(t *testing.T) {
	ctx := context.Background()
	lab := &answering{before: func(request *transport.Request) (*transport.Response, error) {
		if request.Method != http.MethodGet || len(request.Body) != 0 {
			t.Errorf("wrong request %s", request)
		}
		return nil, nil
	}}
	driver := native.RestDriver{Connection: over(t, lab)}
	response, err := readVersion(ctx, driver)
	if err != nil || response.StatusCode != 200 || string(response.Body) != version {
		t.Fatalf("got %v, %v", response, err)
	}
	if cookies := response.Header.Values("set-cookie"); len(cookies) != 2 || cookies[1] != "b=é" {
		t.Fatalf("got cookies %q", cookies)
	}

	lab.before = func(*transport.Request) (*transport.Response, error) { return nil, errors.New(password) }
	plan := declared.DeclaredPlan{Desired: &declared.Declaration{Application: "/Common/shop", Resources: []declared.DeclaredResource{
		{Kind: "tm:ltm:pool", Properties: map[string]any{"name": "web"}},
	}}}
	providers := native.Providers{}
	for name, read := range map[string]func() error{
		"route":       func() error { _, err := readVersion(ctx, driver); return err },
		"timing":      func() error { _, err := driver.SampleRuleTiming(ctx, providers, "/Common/rule"); return err },
		"connections": func() error { _, err := driver.SampleConnections(ctx, providers, 443); return err },
		"declared":    func() error { _, err := driver.DeclaredApplications(ctx, providers); return err },
		"application": func() error { _, err := driver.DeclaredApplication(ctx, providers, "/Common/shop"); return err },
		"check":       func() error { _, err := driver.CheckDeclared(ctx, providers, plan); return err },
	} {
		err := read()
		checkText(t, err)
		var failure *bigip.APIError
		if !errors.As(err, &failure) || !errors.Is(err, bigip.ErrUnavailable) {
			t.Errorf("%s: got %v", name, err)
		}
	}
	if _, err := (native.RestDriver{}).DeclaredApplications(ctx, providers); err == nil {
		t.Error("a driver without a connection read a device")
	}
}

func TestRawResponsesMustBeCorrect(t *testing.T) {
	for name, answer := range map[string]*transport.Response{
		"status": {Status: 65736},
		"zero":   {},
		"name":   {Status: 200, Header: http.Header{"not a name": {"text"}}},
		"line":   {Status: 200, Header: http.Header{"X-Text": {"two\nlines"}}},
		"null":   {Status: 200, Header: http.Header{"X-Text": {"a\x00b"}}},
	} {
		lab := &answering{before: func(*transport.Request) (*transport.Response, error) { return answer, nil }}
		var failure *bigip.APIError
		if _, err := readVersion(context.Background(), native.RestDriver{Connection: over(t, lab)}); !errors.As(err, &failure) {
			t.Errorf("%s: got %v", name, err)
		}
	}
}

func TestRawCallsEndWithTheirContext(t *testing.T) {
	ctx, stop := context.WithCancel(context.Background())
	release := make(chan struct{})
	defer close(release)
	requests := 0
	lab := &answering{before: func(*transport.Request) (*transport.Response, error) {
		requests++
		stop()
		<-release
		return nil, errors.New("late")
	}}
	driver := native.RestDriver{Connection: over(t, lab)}
	for range 2 { // the second call starts with a context that ended
		if _, err := readVersion(ctx, driver); !errors.Is(err, context.Canceled) {
			t.Errorf("got %v", err)
		}
	}
	if requests != 1 {
		t.Errorf("the device got %d requests", requests)
	}
}

func TestConcurrentRawReadsAndAPanic(t *testing.T) {
	broken := &answering{before: func(*transport.Request) (*transport.Response, error) { panic("stop") }}
	if _, err := readVersion(context.Background(), native.RestDriver{Connection: over(t, broken)}); err == nil {
		t.Error("a panic gave a response")
	}
	driver := native.RestDriver{Connection: over(t, &answering{})}
	var group sync.WaitGroup
	for range 64 {
		group.Add(1)
		go func() {
			defer group.Done()
			if _, err := readVersion(context.Background(), driver); err != nil {
				t.Error(err)
			}
		}()
	}
	group.Wait()
}

// shell answers for tmsh over iControl REST.
func shell(answer func(command string) (*transport.Response, error)) *answering {
	return &answering{before: func(request *transport.Request) (*transport.Response, error) {
		if request.Target != "/mgmt/tm/util/bash" {
			return nil, nil
		}
		return answer(string(request.Body))
	}}
}

func done(string) (*transport.Response, error) {
	return &transport.Response{Status: 200, Header: http.Header{"Content-Type": {"application/json"}},
		Body: []byte(`{"kind":"tm:util:bash:runstate","command":"run","commandResult":"done\n__bigip_shell_status=0\n"}`)}, nil
}

func tmshOver(t *testing.T, device *answering) native.TmshDriver {
	t.Helper()
	return native.TmshDriver{Connection: connection(t)(native.ShellOverREST(over(t, device)))}
}

var save = tmsh.TmshCommand{Verb: tmsh.TmshSave, Component: "sys config"}

func expectDelivery(t *testing.T, err error, delivery tmsh.TmshDelivery) {
	t.Helper()
	checkText(t, err)
	var failure *tmsh.TmshError
	if !errors.As(err, &failure) || failure.Delivery != delivery {
		t.Fatalf("expected %s, got %v", delivery, err)
	}
}

func TestRawTmsh(t *testing.T) {
	ctx := context.Background()
	answer := done
	driver := tmshOver(t, shell(func(command string) (*transport.Response, error) { return answer(command) }))
	help, err := driver.Read(ctx, native.Providers{}, tmsh.TmshQuery{Action: tmsh.TmshHelp, Component: "ltm"})
	if err != nil || help.Text != "done" {
		t.Fatalf("got %+v, %v", help, err)
	}
	writer := driver.Writer(native.Providers{})
	if output, err := writer.Run(ctx, save); err != nil || output != "done" {
		t.Fatalf("got %q, %v", output, err)
	}
	answer = func(string) (*transport.Response, error) { return nil, errors.New(password) }
	_, err = writer.Run(ctx, save)
	expectDelivery(t, err, tmsh.TmshMaybeDelivered)
	_, err = (native.TmshDriver{}).Writer(native.Providers{}).Run(ctx, save)
	expectDelivery(t, err, tmsh.TmshNotSent)
}

func TestACancelledChangeSaysIfItCouldGoOut(t *testing.T) {
	ctx, stop := context.WithTimeout(context.Background(), time.Minute)
	defer stop()
	release := make(chan struct{})
	defer close(release)
	changes := 0
	driver := tmshOver(t, shell(func(string) (*transport.Response, error) {
		changes++
		stop()
		<-release
		return nil, errors.New("late")
	}))
	_, err := driver.Writer(native.Providers{}).Run(ctx, save)
	expectDelivery(t, err, tmsh.TmshMaybeDelivered)
	if !errors.Is(err, context.Canceled) || changes != 1 {
		t.Errorf("%d changes, %v", changes, err)
	}
	_, err = driver.Writer(native.Providers{}).Run(ctx, save)
	expectDelivery(t, err, tmsh.TmshNotSent)
	if changes != 1 {
		t.Errorf("a context that ended sent %d changes", changes)
	}
}

func TestAWriterDoesNotShowItsResolver(t *testing.T) {
	writer := native.TmshDriver{}.Writer(native.Providers{Secrets: secret.EnvSecretResolver{Prefix: "sentinel"}})
	for _, format := range []string{"%v", "%+v", "%#v"} {
		if text := fmt.Sprintf(format, writer); strings.Contains(text, "sentinel") {
			t.Errorf("%s: %s", format, text)
		}
	}
}

func TestAViewGivesItsTypedModel(t *testing.T) {
	source := filepath.Join(t.TempDir(), "tenant.scf")
	const scf = `
ltm node /T/n { address 192.0.2.1 }
ltm pool /T/backend { members { /T/n:80 { address 192.0.2.1 } } }
ltm virtual /T/web {
    destination /T/192.0.2.42:443
    pool /T/backend
}
`
	if err := os.WriteFile(source, []byte(scf), 0o600); err != nil {
		t.Fatal(err)
	}
	driver := native.ArchiveDriver{Connection: connection(t)(native.File(source))}
	_, device := open(t, native.Drivers{"east-a": {driver}}, native.Providers{})
	view, err := device.Load(context.Background(), native.LoadOptions{Kinds: []string{"ltm/virtual"}, Follow: []string{"default-pool.members.node"}, Whole: true})
	if err != nil {
		t.Fatal(err)
	}
	typed, err := view.Model(bigip.Client{})
	if err != nil {
		t.Fatal(err)
	}
	virtual, err := typed.LtmVirtual("/T/web")
	if err != nil {
		t.Fatal(err)
	}
	backend, err := virtual.DefaultPool()
	if err != nil || backend.Name() != "/T/backend" || len(backend.Members()) != 1 || typed.Authority() != "east-a" {
		t.Fatalf("pool %v, %v", backend, err)
	}
	_ = view.Close()
	if _, err := view.Model(bigip.Client{}); err == nil {
		t.Error("a closed view gave a model")
	}
}

func TestProjectedInventory(t *testing.T) {
	const target = "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition" +
		"&%24filter=partition%20eq%20Common&%24top=2&%24skip=0"
	lab := &answering{before: func(request *transport.Request) (*transport.Response, error) {
		if request.Method != http.MethodGet || len(request.Body) != 0 {
			t.Errorf("unexpected request %s", request)
		}
		if request.Target != target {
			return nil, nil
		}
		return &transport.Response{Status: 200, Header: http.Header{"Content-Type": {"application/json"}},
			Body: []byte(`{"kind":"tm:ltm:monitor:http:httpcollectionstate","totalItems":1,"items":[
				{"name":"probe","partition":"Common","fullPath":"/Common/probe","generation":12,"interval":5}]}`)}, nil
	}}
	driver := native.RestDriver{Connection: over(t, lab)}
	result, err := driver.Inventory(context.Background(), native.Providers{}, native.InventoryRequest{
		Authority: "site", Kind: "ltm/monitor/http", Partition: "Common",
		Fields: []string{"interval"}, PageSize: 2, MaxRows: 2,
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.Authority != "site" || result.Member != "machineId:lab" || result.Version != "21.1.0.1" ||
		result.Build != "0.0.26" || result.ReadAt.UnixMilli() <= 0 || len(result.Observations) != 1 {
		t.Fatalf("unexpected inventory: %+v", result)
	}
	row := result.Observations[0]
	revision, known := row.Revision()
	interval, present := row.Field("interval")
	number, integer := interval.Value.Integer()
	if row.Key().Name != "/Common/probe" || !known || revision != 12 || len(row.Fields()) != 1 ||
		!present || interval.State != native.Known || !integer || number != 5 {
		t.Fatalf("unexpected row: %v %d %v %+v", row.Key(), revision, known, interval)
	}
}
