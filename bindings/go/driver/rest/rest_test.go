// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package rest_test

import (
	"bytes"
	"context"
	"net/http"
	"net/url"
	"os"
	"reflect"
	"strconv"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/driver/rest"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func TestVirtualRouteFixture(t *testing.T) {
	value := os.Getenv("BIGIP_REST_FIXTURE_PORT")
	if value == "" {
		t.Skip("run with the loopback HTTPS fixture")
	}
	port, err := strconv.ParseUint(value, 10, 16)
	if err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	verifyTLS := false
	driver := transport.REST("127.0.0.1", "reader", "fixture")
	driver.Port, driver.VerifyTLS = uint16(port), &verifyTLS
	appliance := adaptor.New((bigip.Client{}), "fixture", driver)
	const path = "/mgmt/tm/ltm/virtual"
	collection, err := appliance.Route(path)
	if err != nil {
		t.Fatal(err)
	}
	reply, err := collection.Get(ctx, url.Values{"$select": {"name,partition,destination,pool"}, "$top": {"10"}})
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
	instance, err := appliance.Route(path+"/{resource-id}", key)
	if err != nil {
		t.Fatal(err)
	}
	reply, err = instance.Get(ctx, nil)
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
	for _, route := range []rest.Route{collection, instance} {
		reply, err := route.Options(ctx, nil)
		if err != nil || reply.StatusCode != http.StatusNoContent || reply.Header.Get("Allow") != "GET, OPTIONS" || len(reply.Body) != 0 {
			t.Fatalf("OPTIONS: %+v %v", reply, err)
		}
	}
}

func TestRESTInspectRejectsMutationBeforeConnecting(t *testing.T) {
	bridge := os.Getenv("BIGIP_TEST_BRIDGE")
	if bridge == "" {
		t.Skip("set BIGIP_TEST_BRIDGE to the built bridge to replay fixtures")
	}
	client := bigip.Client{Executable: bridge}
	_, err := rest.InspectREST(context.Background(), client, rest.RESTInspection{
		Driver: transport.ReadDriver{Kind: transport.RESTDriver, Host: "test.invalid", Username: "reader", Password: "fixture"},
		Method: "POST",
		Route:  "/mgmt/tm/ltm/virtual",
	})
	rejection, ok := err.(*bigip.APIError)
	if !ok || rejection.Code != "bigip.protocol.invalid-request" {
		t.Fatalf("inspect POST = %v", err)
	}
}
