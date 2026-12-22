// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package rest_test

import (
	"bytes"
	"context"
	"errors"
	"net"
	"net/http"
	"net/url"
	"os"
	"reflect"
	"strings"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
)

func TestVirtualRouteFixture(t *testing.T) {
	value := os.Getenv("BIGIP_REST_FIXTURE_PORT")
	if value == "" {
		t.Skip("run with the loopback HTTPS fixture")
	}
	ctx := context.Background()
	connection, err := native.HTTPS(net.JoinHostPort("127.0.0.1", value), "reader", native.TLSOptions{InsecureSkipVerify: true})
	if err != nil {
		t.Fatal(err)
	}
	defer connection.Close()
	driver := native.RestDriver{Connection: connection}
	providers := native.Providers{Credentials: func(context.Context, string, string) ([]byte, error) {
		return []byte("fixture"), nil
	}}
	const path = "/mgmt/tm/ltm/virtual"
	collection := rest.RESTInspection{Route: path, Query: url.Values{"$select": {"name,partition,destination,pool"}, "$top": {"10"}}}
	reply, err := driver.Inspect(ctx, providers, collection)
	if err != nil || reply.StatusCode != http.StatusOK {
		t.Fatalf("collection GET: %d %v", reply.StatusCode, err)
	}
	var list struct{ Items []struct{ Name string } }
	if err := reply.DecodeJSON(&list); err != nil || len(list.Items) != 1 || list.Items[0].Name != "checkout" {
		t.Fatalf("collection body: %+v %v", list, err)
	}
	if got := reply.Header.Values("Set-Cookie"); !reflect.DeepEqual(got, []string{"a=1", "b=2"}) {
		t.Fatalf("collection cookies: %v", got)
	}
	const key = "/Tenant/Apps/checkout"
	instance := rest.RESTInspection{Route: path + "/{resource-id}", Parameters: []string{key}}
	reply, err = driver.Inspect(ctx, providers, instance)
	if err != nil || reply.StatusCode != http.StatusOK {
		t.Fatalf("instance GET: %d %v", reply.StatusCode, err)
	}
	var virtual struct{ FullPath string }
	if err := reply.DecodeJSON(&virtual); err != nil || virtual.FullPath != key {
		t.Fatalf("instance body: %+v %v", virtual, err)
	}
	if !bytes.HasPrefix(reply.Body, []byte(`  {"name": "checkout",`)) ||
		!bytes.HasSuffix(reply.Body, []byte("}  ")) {
		t.Fatalf("instance bytes changed: %q", reply.Body)
	}
	for _, inspection := range []rest.RESTInspection{{Route: path}, instance} {
		inspection.Method = http.MethodOptions
		reply, err := driver.Inspect(ctx, providers, inspection)
		if err != nil || reply.StatusCode != http.StatusNoContent || reply.Header.Get("Allow") != "GET, OPTIONS" || len(reply.Body) != 0 {
			t.Fatalf("OPTIONS: %+v %v", reply, err)
		}
	}
}

func TestInspectRefusesAChangeAndARepeatedQuery(t *testing.T) {
	connection, err := native.HTTPS("test.invalid:443", "reader", native.TLSOptions{})
	if err != nil {
		t.Fatal(err)
	}
	defer connection.Close()
	driver := native.RestDriver{Connection: connection}
	inspection := rest.RESTInspection{Method: http.MethodPost, Route: "/mgmt/tm/ltm/virtual"}
	_, err = driver.Inspect(context.Background(), native.Providers{}, inspection)
	var rejection *bigip.APIError
	if !errors.As(err, &rejection) || rejection.Code != "bigip.protocol.invalid-request" {
		t.Errorf("inspect POST = %v", err)
	}
	inspection = rest.RESTInspection{Route: "/mgmt/tm/ltm/virtual", Query: url.Values{"$top": {"1", "2"}}}
	if _, err := driver.Inspect(context.Background(), native.Providers{}, inspection); err == nil || !strings.Contains(err.Error(), "$top") {
		t.Errorf("a repeated query parameter = %v", err)
	}
}
