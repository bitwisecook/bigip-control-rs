// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bytes"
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
	_ "github.com/bitwisecook/bigip-control-rs/bindings/go/native"
)

const (
	secret  = "sentinel-hunter2"
	version = `{"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}`
)

// device is a device in memory that has one monitor.
type device struct {
	before  func(*http.Request, []byte) (*http.Response, error)
	shown   string
	lock    sync.Mutex
	changes []string
	bodies  []io.ReadCloser
	printed string
}

func (device *device) RoundTrip(request *http.Request) (*http.Response, error) {
	device.lock.Lock()
	defer device.lock.Unlock()
	var body []byte
	if request.Body != nil {
		device.printed = fmt.Sprintf("%v %+v %#v", request, request, request.Body)
		body, _ = io.ReadAll(request.Body)
		device.bodies = append(device.bodies, request.Body)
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
		if request.Method == http.MethodPatch {
			device.changes = append(device.changes, string(body))
		}
		field := ""
		if len(device.changes) != 0 {
			field = `,"password":"` + device.shown + `"`
		}
		_, _ = answer.WriteString(`{"kind":"tm:ltm:monitor:http:httpstate","name":"probe","fullPath":"/Common/probe"` + field + "}")
	default:
		answer.WriteHeader(http.StatusNotFound)
		_, _ = answer.WriteString(`{"code":404,"message":"The requested object was not found."}`)
	}
	return answer.Result(), nil
}

func adaptor(device *device, resolver bigip.SecretResolver) bigip.Adaptor {
	driver := bigip.RESTOver("bigip.example", device)
	driver.Port = 8443
	driver.Secrets = resolver
	driver.TransportVerifiesTLS = true // the device is in this process
	return bigip.Client{Executable: "must-not-start"}.Adaptor("site", driver)
}

func readVersion(ctx context.Context, device *device) (bigip.Response, error) {
	route, err := adaptor(device, nil).Route("/mgmt/tm/sys/version")
	if err != nil {
		return bigip.Response{}, err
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

	offline := errors.New(secret)
	lab.before = func(*http.Request, []byte) (*http.Response, error) { return nil, offline }
	site := adaptor(lab, nil)
	pool, _ := site.Pool("/Common/web")
	rule, _ := site.Rule("/Common/rule")
	plan := bigip.DeclaredPlan{Desired: &bigip.Declaration{Application: "/Common/shop", Resources: []bigip.DeclaredResource{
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
		"load":        func() error { _, err := site.Load(ctx, "ltm pool", bigip.LoadOptions{}); return err },
	} {
		err := read()
		checkText(t, err)
		var failure *bigip.APIError
		if !errors.Is(err, offline) || !errors.As(err, &failure) {
			t.Errorf("%s: got %v", name, err)
		}
	}
	_, err = site.ApplyDeclared(ctx, plan, bigip.DeclaredApplyOptions{})
	if err == nil || !strings.Contains(err.Error(), "declared_apply does not accept a driver of the caller") {
		t.Errorf("got %v", err)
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

func TestWriteSecret(t *testing.T) {
	ctx := context.Background()
	gives := bigip.SecretResolverFunc(func(context.Context, bigip.SecretLookup) ([]byte, error) { return []byte(secret), nil })
	write := func(lab *device, resolver bigip.SecretResolver, path string) (bigip.SecretState, error) {
		return adaptor(lab, resolver).WriteSecret(ctx, "ltm monitor http", path, "password", bigip.SecretToken{Secret: "checkout-probe"})
	}
	lab := &device{shown: "$M$ab$sealed"}
	state, err := write(lab, gives, "/Common/probe")
	if err != nil || state != bigip.SecretEncrypted || len(lab.changes) != 1 || lab.changes[0] != `{"password":"`+secret+`"}` {
		t.Fatalf("got %s, %v", state, err)
	}
	if lab.printed == "" || strings.Contains(lab.printed, "sentinel") || strings.Contains(lab.printed, "115 101 110") {
		t.Fatalf("the request shows its body: %s", lab.printed)
	}
	if count, err := lab.bodies[0].Read(make([]byte, 64)); count != 0 || !errors.Is(err, http.ErrBodyReadAfterClose) {
		t.Fatalf("the body has %d bytes after Close: %v", count, err)
	}

	refuse := func(name string, lab *device, resolver bigip.SecretResolver, path string, reason bigip.SecretReason) error {
		t.Helper()
		_, err := write(lab, resolver, path)
		checkText(t, err)
		var failure *bigip.SecretError
		if !errors.As(err, &failure) || failure.Reason != reason {
			t.Fatalf("%s: got %v", name, err)
		}
		return err
	}
	offline := errors.New(secret)
	lost := &device{before: func(_ *http.Request, body []byte) (*http.Response, error) {
		if len(body) != 0 {
			return nil, offline
		}
		return nil, nil
	}}
	if err := refuse("lost", lost, gives, "/Common/probe", bigip.SecretUncertain); !errors.Is(err, offline) {
		t.Errorf("got %v", err)
	}
	refuse("clear", &device{shown: secret}, gives, "/Common/probe", bigip.SecretNotEncrypted)
	refuse("refused", &device{before: func(_ *http.Request, body []byte) (*http.Response, error) {
		if len(body) == 0 {
			return nil, nil
		}
		return &http.Response{StatusCode: 400, Body: io.NopCloser(bytes.NewReader(body))}, nil
	}}, gives, "/Common/probe", bigip.SecretRefused)
	refuse("absent", lab, gives, "/Common/absent", bigip.SecretNotWritten)
	refuse("no resolver", lab, nil, "/Common/probe", bigip.SecretNoResolver)
	if len(lab.changes) != 1 {
		t.Errorf("got %d changes", len(lab.changes))
	}
}

func TestTmsh(t *testing.T) {
	ctx := context.Background()
	offline := errors.New(secret)
	requests := 0
	lab := &device{before: func(request *http.Request, _ []byte) (*http.Response, error) {
		if request.URL.Path != "/mgmt/tm/util/bash" {
			return nil, nil
		}
		if requests++; requests > 2 {
			return nil, offline
		}
		return &http.Response{StatusCode: 200, Header: http.Header{"Content-Type": {"application/json"}},
			Body: io.NopCloser(strings.NewReader(`{"kind":"tm:util:bash:runstate","command":"run",` +
				`"commandResult":"done\n__tcl_lsp_tmsh_status=ok\n"}`))}, nil
	}}
	site := adaptor(lab, nil)
	help, err := site.Tmsh(ctx, bigip.TmshQuery{Action: bigip.TmshHelp, Component: "ltm"})
	if err != nil || help.Text != "done" {
		t.Fatalf("got %+v, %v", help, err)
	}
	save := bigip.TmshCommand{Verb: bigip.TmshSave, Component: "sys config"}
	if output, err := site.TmshWriter().Run(ctx, save); err != nil || output != "done" {
		t.Fatalf("got %q, %v", output, err)
	}
	_, err = site.TmshWriter().Run(ctx, save)
	checkText(t, err)
	var failure *bigip.TmshError
	if !errors.As(err, &failure) || failure.Delivery != bigip.TmshMaybeDelivered || !errors.Is(err, offline) {
		t.Fatalf("got %v", err)
	}
}
