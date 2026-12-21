// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/declared"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/tmsh"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
	_ "github.com/bitwisecook/bigip-control-rs/bindings/go/transport/native"
)

const (
	password = "sentinel-hunter2"
	version  = `{"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}`
)

// device is a device in memory that has one monitor.
type device struct {
	before func(*http.Request, []byte) (*http.Response, error)
	lock   sync.Mutex
}

func (device *device) RoundTrip(request *http.Request) (*http.Response, error) {
	device.lock.Lock()
	defer device.lock.Unlock()
	var body []byte
	if request.Body != nil {
		body, _ = io.ReadAll(request.Body)
		defer request.Body.Close()
	}
	if request.Header.Get("Authorization") != "" {
		return nil, errors.New("the request has credentials")
	}
	if device.before != nil {
		if response, err := device.before(request, body); response != nil || err != nil {
			return response, err
		}
	}
	answer := httptest.NewRecorder()
	answer.Header().Set("Content-Type", "application/json")
	answer.Header()["Set-Cookie"] = []string{"a=1", "b=\xe9"}
	switch request.URL.EscapedPath() {
	case "/mgmt/tm/sys/version":
		_, _ = answer.WriteString(version)
	case "/mgmt/tm/cm/device":
		_, _ = answer.WriteString(`{"items":[{"selfDevice":true,"machineId":"lab"}]}`)
	case "/mgmt/tm/ltm/monitor/http/~Common~probe":
		_, _ = answer.WriteString(`{"kind":"tm:ltm:monitor:http:httpstate","name":"probe","fullPath":"/Common/probe"}`)
	default:
		answer.WriteHeader(http.StatusNotFound)
		_, _ = answer.WriteString(`{"code":404,"message":"The requested object was not found."}`)
	}
	return answer.Result(), nil
}

func fixtureDriver(device *device) transport.ReadDriver {
	driver := transport.RESTOver("bigip.example", device)
	driver.Port = 8443
	driver.TransportVerifiesTLS = true // the device is in this process
	return driver
}

func connect(device *device) adaptor.Adaptor {
	return adaptor.New(bigip.Client{Executable: "must-not-start"}, "site", fixtureDriver(device))
}

func readVersion(ctx context.Context, device *device) (rest.Response, error) {
	route, err := rest.NewRoute(bigip.Client{Executable: "must-not-start"}, fixtureDriver(device), "/mgmt/tm/sys/version")
	if err != nil {
		return rest.Response{}, err
	}
	return route.Get(ctx, nil)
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

func TestReads(t *testing.T) {
	ctx := context.Background()
	lab := &device{before: func(request *http.Request, _ []byte) (*http.Response, error) {
		if request.URL.Host != "bigip.example:8443" || request.URL.Scheme != "https" || request.Body != nil {
			t.Errorf("wrong request %s", request.URL)
		}
		return nil, nil
	}}
	response, err := readVersion(ctx, lab)
	if err != nil || response.StatusCode != 200 || string(response.Body) != version {
		t.Fatalf("got %v, %v", response, err)
	}
	if cookies := response.Header.Values("set-cookie"); len(cookies) != 2 || cookies[1] != "b=é" {
		t.Fatalf("got cookies %q", cookies)
	}

	offline := errors.New(password)
	lab.before = func(*http.Request, []byte) (*http.Response, error) { return nil, offline }
	site := connect(lab)
	pool, _ := site.Pool("/Common/web")
	rule, _ := site.Rule("/Common/rule")
	plan := declared.DeclaredPlan{Desired: &declared.Declaration{Application: "/Common/shop", Resources: []declared.DeclaredResource{
		{Kind: "tm:ltm:pool", Properties: map[string]any{"name": "web"}},
	}}}
	for name, read := range map[string]func() error{
		"route":       func() error { _, err := readVersion(ctx, lab); return err },
		"pool":        func() error { _, err := pool.Members(ctx); return err },
		"timing":      func() error { _, err := rule.SampleTiming(ctx); return err },
		"connections": func() error { _, err := site.SampleConnections(ctx, 443); return err },
		"declared":    func() error { _, err := site.DeclaredApplications(ctx); return err },
		"application": func() error { _, err := site.DeclaredApplication(ctx, "/Common/shop"); return err },
		"check":       func() error { _, err := site.CheckDeclared(ctx, plan); return err },
		"load":        func() error { _, err := site.Load(ctx, "ltm pool", adaptor.LoadOptions{}); return err },
	} {
		err := read()
		checkText(t, err)
		var failure *bigip.APIError
		if !errors.Is(err, offline) || !errors.As(err, &failure) {
			t.Errorf("%s: got %v", name, err)
		}
	}
}

func TestResponsesMustBeCorrect(t *testing.T) {
	for name, answer := range map[string]*http.Response{
		"status":  {StatusCode: 65736, Body: http.NoBody},
		"zero":    {Body: http.NoBody},
		"no body": {StatusCode: 200},
		"name":    {StatusCode: 200, Body: http.NoBody, Header: http.Header{"not a name": {"text"}}},
		"line":    {StatusCode: 200, Body: http.NoBody, Header: http.Header{"X-Text": {"two\nlines"}}},
		"null":    {StatusCode: 200, Body: http.NoBody, Header: http.Header{"X-Text": {"a\x00b"}}},
	} {
		lab := &device{before: func(*http.Request, []byte) (*http.Response, error) { return answer, nil }}
		var failure *bigip.APIError
		if _, err := readVersion(context.Background(), lab); !errors.As(err, &failure) {
			t.Errorf("%s: got %v", name, err)
		}
	}
	lab := &device{before: func(*http.Request, []byte) (*http.Response, error) {
		return &http.Response{StatusCode: 200, Body: io.NopCloser(io.MultiReader(
			strings.NewReader("{"), failingReader{},
		))}, nil
	}}
	if _, err := readVersion(context.Background(), lab); !errors.Is(err, io.ErrUnexpectedEOF) {
		t.Errorf("got %v", err)
	}
}

type failingReader struct{}

func (failingReader) Read([]byte) (int, error) { return 0, io.ErrUnexpectedEOF }

func TestContextAndPanic(t *testing.T) {
	ctx, stop := context.WithCancel(context.Background())
	lab := &device{before: func(request *http.Request, _ []byte) (*http.Response, error) {
		stop()
		<-request.Context().Done()
		return nil, request.Context().Err()
	}}
	for range 2 { // the second call starts with a context that ended
		if _, err := readVersion(ctx, lab); !errors.Is(err, context.Canceled) {
			t.Errorf("got %v", err)
		}
	}

	lab.before = func(*http.Request, []byte) (*http.Response, error) { panic("stop") }
	func() {
		defer func() {
			if value := recover(); value != "stop" {
				t.Errorf("got %v", value)
			}
		}()
		_, _ = readVersion(context.Background(), lab)
	}()

	lab.before = nil
	var group sync.WaitGroup
	for range 64 {
		group.Add(1)
		go func() {
			defer group.Done()
			if _, err := readVersion(context.Background(), &device{}); err != nil {
				t.Error(err)
			}
		}()
	}
	group.Wait()
}

func TestTmsh(t *testing.T) {
	ctx := context.Background()
	offline := errors.New(password)
	requests := 0
	lab := &device{before: func(request *http.Request, body []byte) (*http.Response, error) {
		if request.URL.Path != "/mgmt/tm/util/bash" {
			return nil, nil
		}
		if requests++; requests > 2 {
			return nil, offline
		}
		trailer := "__bigip_shell_status=0"
		if !strings.Contains(string(body), strings.SplitN(trailer, "=", 2)[0]) {
			t.Errorf("the command omitted the status trailer: %s", body)
		}
		return &http.Response{StatusCode: 200, Header: http.Header{"Content-Type": {"application/json"}},
			Body: io.NopCloser(strings.NewReader(`{"kind":"tm:util:bash:runstate","command":"run",` +
				`"commandResult":"done\n` + trailer + `\n"}`))}, nil
	}}
	client := bigip.Client{Executable: "must-not-start"}
	driver := fixtureDriver(lab)
	help, err := tmsh.Read(ctx, client, driver, tmsh.TmshQuery{Action: tmsh.TmshHelp, Component: "ltm"})
	if err != nil || help.Text != "done" {
		t.Fatalf("got %+v, %v", help, err)
	}
	writer := tmsh.NewTmshWriter(client, driver)
	save := tmsh.TmshCommand{Verb: tmsh.TmshSave, Component: "sys config"}
	if output, err := writer.Run(ctx, save); err != nil || output != "done" {
		t.Fatalf("got %q, %v", output, err)
	}
	_, err = writer.Run(ctx, save)
	checkText(t, err)
	var failure *tmsh.TmshError
	if !errors.As(err, &failure) || failure.Delivery != tmsh.TmshMaybeDelivered || !errors.Is(err, offline) {
		t.Fatalf("got %v", err)
	}
}
