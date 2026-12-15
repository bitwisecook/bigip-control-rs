// SPDX-License-Identifier: MIT

package bigip

import (
	"context"
	"net/netip"
	"os"
	"strconv"
	"strings"
	"testing"
)

func fixtureValue[T any](t *testing.T, value T, err error) T {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
	return value
}

func TestManagedTmshFixture(t *testing.T) {
	var driver ReadDriver
	var portText string
	if os.Getenv("BIGIP_TMSH_TRANSPORT") == "rest" {
		host := os.Getenv("BIGIP_HOST")
		connection := REST(host, os.Getenv("BIGIP_USERNAME"), os.Getenv("BIGIP_PASSWORD"))
		verify := host != "127.0.0.1" || os.Getenv("BIGIP_REST_TEST_INSECURE") != "1"
		connection.VerifyTLS = &verify
		tmsh, err := TMSHOverREST(connection)
		driver = fixtureValue(t, tmsh, err)
		portText = os.Getenv("BIGIP_REST_PORT")
	} else {
		portText = os.Getenv("BIGIP_SSH_FIXTURE_PORT")
		if portText == "" {
			t.Skip("requires a loopback tmsh fixture")
		}
		driver = TMSHOverSSH("127.0.0.1", "reader", "fixture", os.Getenv("BIGIP_SSH_FIXTURE_KNOWN_HOSTS"))
	}
	port, err := strconv.ParseUint(portText, 10, 16)
	if err != nil {
		t.Fatal(err)
	}
	driver.Port = uint16(port)
	appliance := (Client{}).Adaptor("fixture", driver)
	ctx := context.Background()

	virtual, err := appliance.VirtualServer("/Tenant/App/checkout")
	if err != nil {
		t.Fatal(err)
	}
	readback, err := virtual.ReadConfiguration(ctx)
	observation := fixtureValue(t, readback, err)
	destination := observation.Destination
	domain, explicit := destination.RouteDomain()
	listener, hasPort := destination.Port()
	if destination.IP() != netip.MustParseAddr("2001:db8::10") || !explicit || domain != 0 || !hasPort || listener != 443 {
		t.Fatalf("unexpected destination: %v", destination)
	}
	rules := observation.Rules
	if len(rules) != 1 {
		t.Fatalf("rules: %v", rules)
	}
	source, err := rules[0].Source(ctx)
	if err != nil || !strings.Contains(source, "HTTP_REQUEST") {
		t.Fatalf("rule source: %q, %v", source, err)
	}
	pool := observation.Pool
	if pool == nil || pool.Path() != "/Tenant/App/backend" {
		t.Fatalf("pool: %v", pool)
	}
	members, err := pool.Members(ctx)
	if err != nil || len(members) != 1 || members[0].Endpoint == nil {
		t.Fatalf("members: %v, %v", members, err)
	}
	member := members[0].Endpoint
	memberPort, hasPort := member.Port()
	if member.IP() != netip.MustParseAddr("192.0.2.21") || !hasPort || memberPort != 8443 {
		t.Fatalf("unexpected member endpoint: %v", member)
	}
	policy, err := pool.MonitorPolicy(ctx)
	if err != nil || policy.Mode != "all_of" {
		t.Fatalf("monitor policy: %v, %v", policy, err)
	}
	monitors, err := pool.Monitors(ctx)
	if err != nil || len(monitors) != 1 {
		t.Fatalf("monitors: %v, %v", monitors, err)
	}
	kind, err := monitors[0].Type(ctx)
	if fixtureValue(t, kind, err) != "tcp" {
		t.Fatalf("monitor type: %s", kind)
	}
	interval, err := monitors[0].Interval(ctx)
	timeout, timeoutErr := monitors[0].Timeout(ctx)
	if fixtureValue(t, interval, err) != 5 || fixtureValue(t, timeout, timeoutErr) != 16 {
		t.Fatalf("monitor interval and timeout: %d, %d", interval, timeout)
	}
}
