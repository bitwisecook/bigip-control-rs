// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"net/netip"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

const connectionTarget = "/mgmt/tm/sys/connection?options=cs-client-addr,2001:db8::80%257,cs-client-port,4321,ss-server-port,8443,all-properties"

func connectionQuery() profile.ConnectionLookup {
	return profile.ConnectionLookup{
		Endpoints: map[profile.ConnectionEnd]profile.EndpointMatch{
			profile.Client: {IP: netip.MustParseAddr("2001:db8::80"), RouteDomain: new(model.RouteDomain(7)), Port: new(uint16(4321))},
			profile.Origin: {Port: new(uint16(8443))},
		},
		MaxRows: 10,
	}
}

func connectionReply(originPort uint16) *transport.Response {
	body := fmt.Sprintf(`{"kind":"tm:sys:connection:connectionstats","selfLink":%q,"entries":{"row":{"nestedStats":{"entries":{
		"csClientAddr":{"description":"2001:db8::80%%7"},"csClientPort":{"value":4321},
		"csServerAddr":{"description":"192.0.2.9"},"csServerPort":{"value":443},
		"ssClientAddr":{"description":"192.0.2.10"},"ssClientPort":{"value":3210},
		"ssServerAddr":{"description":"198.51.100.10"},"ssServerPort":{"value":%d},
		"csBytesIn":{"value":9007199254740993},"protocol":{"value":6},"slot":{"description":"1"}
	}}}}}`, "https://localhost"+connectionTarget+"&ver=21.1.0.1", originPort)
	return &transport.Response{Status: http.StatusOK, Header: http.Header{"X-F5-Api-Status": {"sampled"}}, Body: []byte(body)}
}

func TestConnectionLookupNative(t *testing.T) {
	lookups := 0
	originPort := uint16(8443)
	lab := &answering{before: func(request *transport.Request) (*transport.Response, error) {
		switch request.Target {
		case "/mgmt/tm/sys/version", "/mgmt/tm/cm/device":
			return nil, nil
		case connectionTarget:
			lookups++
			if request.Method == http.MethodGet && len(request.Body) == 0 {
				return connectionReply(originPort), nil
			}
		}
		return nil, fmt.Errorf("unexpected request %s", request.Target)
	}}
	driver := native.RestDriver{Connection: over(t, lab)}
	query := connectionQuery()
	sample, err := driver.LookupConnections(context.Background(), native.Providers{}, query)
	if err != nil {
		t.Fatal(err)
	}
	if lookups != 1 || sample.Device.Member != "machineId:lab" || sample.ReadStartedAt == nil ||
		sample.ReadStartedAt.Location() != time.UTC || sample.Warning == nil || *sample.Warning != "sampled" {
		t.Fatalf("unexpected sample metadata %+v, %d lookups", sample, lookups)
	}
	client := sample.Query.Endpoints[profile.Client]
	origin := sample.Query.Endpoints[profile.Origin]
	*query.Endpoints[profile.Client].RouteDomain = 8
	if sample.Query.MaxRows != 10 || len(sample.Query.Endpoints) != 2 || client.IP != netip.MustParseAddr("2001:db8::80") ||
		client.RouteDomain == nil || *client.RouteDomain != 7 || client.Port == nil || *client.Port != 4321 ||
		origin.IP.IsValid() || origin.RouteDomain != nil || origin.Port == nil || *origin.Port != 8443 {
		t.Fatalf("unexpected query %+v", sample.Query)
	}
	if len(sample.Connections) != 1 {
		t.Fatalf("expected one row, got %d", len(sample.Connections))
	}
	row := sample.Connections[0]
	if row.Origin == nil || row.Origin.Port == nil || *row.Origin.Port != 8443 ||
		row.ClientLeg.BytesReceived == nil || *row.ClientLeg.BytesReceived != 9007199254740993 ||
		row.ClientLeg.BytesSent != nil || row.IPProtocol == nil || *row.IPProtocol != 6 ||
		row.Slot == nil || *row.Slot != "1" {
		t.Fatalf("unexpected connection %+v", row)
	}

	originPort = 8444
	foreign, err := driver.LookupConnections(context.Background(), native.Providers{}, connectionQuery())
	var problem *bigip.Error
	if !errors.Is(err, bigip.ErrIntegrity) || !errors.As(err, &problem) ||
		problem.Code != "bigip.rest.reply" || lookups != 2 || foreign.Connections != nil {
		t.Fatalf("expected one refused lookup, got %+v, %v, %d lookups", foreign, err, lookups)
	}
}

func TestConnectionLookupRefusesBeforeIO(t *testing.T) {
	calls := 0
	lab := &answering{before: func(request *transport.Request) (*transport.Response, error) {
		calls++
		return nil, fmt.Errorf("unexpected request %s", request.Target)
	}}
	driver := native.RestDriver{Connection: over(t, lab)}
	for name, query := range map[string]profile.ConnectionLookup{
		"empty":   {MaxRows: 10},
		"budget":  {Endpoints: connectionQuery().Endpoints, MaxRows: -1},
		"role":    {Endpoints: map[profile.ConnectionEnd]profile.EndpointMatch{99: {Port: new(uint16(443))}}, MaxRows: 10},
		"no port": {Endpoints: map[profile.ConnectionEnd]profile.EndpointMatch{profile.Origin: {}}, MaxRows: 10},
		"zero":    {Endpoints: map[profile.ConnectionEnd]profile.EndpointMatch{profile.Origin: {Port: new(uint16(0))}}, MaxRows: 10},
		"zone":    {Endpoints: map[profile.ConnectionEnd]profile.EndpointMatch{profile.Client: {IP: netip.MustParseAddr("fe80::1%en0")}}, MaxRows: 10},
		"domain":  {Endpoints: map[profile.ConnectionEnd]profile.EndpointMatch{profile.Client: {RouteDomain: new(model.RouteDomain(0)), Port: new(uint16(443))}}, MaxRows: 10},
	} {
		t.Run(name, func(t *testing.T) {
			if _, err := driver.LookupConnections(context.Background(), native.Providers{}, query); !errors.Is(err, bigip.ErrInvalid) {
				t.Fatalf("expected invalid lookup, got %v", err)
			}
		})
	}
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := driver.LookupConnections(ctx, native.Providers{}, connectionQuery()); !errors.Is(err, context.Canceled) {
		t.Fatalf("expected context cancellation, got %v", err)
	}
	if calls != 0 {
		t.Fatalf("sent %d requests", calls)
	}
}

func TestConnectionLookupCancelsInFlight(t *testing.T) {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	release := make(chan struct{})
	defer close(release)
	lab := &answering{before: func(request *transport.Request) (*transport.Response, error) {
		if request.Target == connectionTarget {
			cancel()
			<-release
			return connectionReply(8443), nil
		}
		return nil, nil
	}}
	driver := native.RestDriver{Connection: over(t, lab)}
	sample, err := driver.LookupConnections(ctx, native.Providers{}, connectionQuery())
	var waiting *native.WaitError
	if !errors.Is(err, context.Canceled) || !errors.As(err, &waiting) || sample.Connections != nil {
		t.Fatalf("expected cancellation without a sample, got %+v, %v", sample, err)
	}
}
