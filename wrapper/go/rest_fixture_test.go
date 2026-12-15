// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package bigip

import (
	"bytes"
	"context"
	"net/http"
	"net/url"
	"os"
	"reflect"
	"strconv"
	"testing"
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
	driver := REST("127.0.0.1", "reader", "fixture")
	driver.Port, driver.VerifyTLS = uint16(port), &verifyTLS
	appliance := (Client{}).Adaptor("fixture", driver)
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
	for _, route := range []Route{collection, instance} {
		reply, err := route.Options(ctx, nil)
		if err != nil || reply.StatusCode != http.StatusNoContent || reply.Header.Get("Allow") != "GET, OPTIONS" || len(reply.Body) != 0 {
			t.Fatalf("OPTIONS: %+v %v", reply, err)
		}
	}
}
