// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"fmt"
	"net/http"
	"net/http/httptest"
	"runtime"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
)

// tokens is a device that logs in, takes tokens back, and refuses each read.
type tokens struct {
	lock   sync.Mutex
	logins int
	valid  map[string]bool
}

func (device *tokens) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	device.lock.Lock()
	defer device.lock.Unlock()
	token, revoke := strings.CutPrefix(r.URL.Path, "/mgmt/shared/authz/tokens/")
	switch {
	case r.Method == http.MethodPost && r.URL.Path == "/mgmt/shared/authn/login":
		device.logins++
		token = fmt.Sprintf("T%d", device.logins)
		device.valid[token] = true
		fmt.Fprintf(w, `{"token":{"token":%q,"timeout":1200,"kind":"shared:authz:tokens:authtokenitemstate"}}`, token)
	case r.Method == http.MethodDelete && revoke:
		delete(device.valid, token)
		fmt.Fprint(w, "{}")
	default:
		w.WriteHeader(http.StatusInternalServerError)
		fmt.Fprint(w, `{"code":500,"message":"broken"}`)
	}
}

func (device *tokens) count() (logins, left int) {
	device.lock.Lock()
	defer device.lock.Unlock()
	return device.logins, len(device.valid)
}

// login opens an adaptor and sends a read that fails.
func login(t *testing.T, server *httptest.Server) (*native.Connection, *native.Adaptor) {
	t.Helper()
	return loginWith(t, server, context.Background())
}

func loginWith(t *testing.T, server *httptest.Server, ctx context.Context) (*native.Connection, *native.Adaptor) {
	t.Helper()
	connection, err := native.HTTPS(server.Listener.Addr().String(), "admin", native.TLSOptions{InsecureSkipVerify: true})
	if err != nil {
		t.Fatal(err)
	}
	providers := native.Providers{Credentials: func(context.Context, string, string) ([]byte, error) { return []byte("right"), nil }}
	adaptor, err := native.Open(context.Background(), native.Drivers{"east": {native.RestDriver{Connection: connection}}}, providers)
	if err != nil {
		t.Fatal(err)
	}
	device, err := adaptor.Device("east")
	if err != nil {
		t.Fatal(err)
	}
	defer device.Close()
	if _, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{key(t, device, "ltm/pool", pool)}}); err == nil {
		t.Fatal("the device answered a read")
	}
	return connection, adaptor
}

func TestCloseGivesTheTokenBack(t *testing.T) {
	device := &tokens{valid: map[string]bool{}}
	server := httptest.NewTLSServer(device)
	defer server.Close()
	for session := 1; session <= 10; session++ {
		connection, adaptor := login(t, server)
		if err := adaptor.Close(); err != nil {
			t.Fatal(err)
		}
		if logins, left := device.count(); logins != session || left != 0 {
			t.Fatalf("%d logins left %d tokens", logins, left)
		}
		if err := connection.Close(); err != nil {
			t.Fatal(err)
		}
	}
}

func TestCloseAfterATimeoutGivesTheTokenBack(t *testing.T) {
	device := &tokens{valid: map[string]bool{}}
	stop := make(chan struct{})
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method == http.MethodGet {
			<-stop
		}
		device.ServeHTTP(w, r)
	}))
	defer server.Close()
	defer close(stop)
	ctx, cancel := context.WithTimeout(context.Background(), 500*time.Millisecond)
	defer cancel()
	_, adaptor := loginWith(t, server, ctx)
	if err := adaptor.Close(); err != nil {
		t.Fatal(err)
	}
	if logins, left := device.count(); logins != 1 || left != 0 {
		t.Fatalf("%d logins left %d tokens", logins, left)
	}
}

func TestAFinaliserGivesTheTokenBack(t *testing.T) {
	device := &tokens{valid: map[string]bool{}}
	server := httptest.NewTLSServer(device)
	defer server.Close()
	login(t, server)
	for end := time.Now().Add(10 * time.Second); time.Now().Before(end); time.Sleep(20 * time.Millisecond) {
		runtime.GC()
		if _, left := device.count(); left == 0 {
			return
		}
	}
	t.Fatal("a forgotten session left its token")
}
