// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package document_test

import (
	"context"
	"errors"
	"fmt"
	"maps"
	"os"
	"slices"
	"strings"
	"testing"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/document"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/document/as3"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/document/declarativeapi"
	_ "github.com/bitwisecook/bigip-control-rs/bindings/go/document/fast"
	_ "github.com/bitwisecook/bigip-control-rs/bindings/go/document/iapps"
	_ "github.com/bitwisecook/bigip-control-rs/bindings/go/document/iappslx"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/document/onboarding"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/objects"
)

func must[T any](t *testing.T) func(T, error) T {
	return func(value T, err error) T {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		return value
	}
}

func read(t *testing.T, name string, parse func([]byte) (*document.Document, error)) *document.Document {
	t.Helper()
	text := must[[]byte](t)(os.ReadFile("../../../fixtures/documents/" + name))
	parsed := must[*document.Document](t)(parse(text))
	for _, finding := range parsed.Findings() {
		if strings.Contains(fmt.Sprintf("%+v", finding), "hush") {
			t.Error("a finding shows a secret")
		}
	}
	return parsed
}

func code(t *testing.T, err error) string {
	t.Helper()
	var problem *bigip.Error
	if !errors.As(err, &problem) {
		t.Fatalf("not an error of the library: %v", err)
	}
	if strings.Contains(err.Error(), "hush") {
		t.Error("the error shows a secret")
	}
	return problem.Code
}

func serviceOf(t *testing.T, declaration *document.Document) as3.ServiceHTTPS {
	t.Helper()
	return must[as3.ServiceHTTPS](t)(document.Get[as3.ServiceHTTPS](declaration, "/shop/web/service"))
}

func TestAServiceLeadsToItsCertificateAndKey(t *testing.T) {
	value := must[document.Value](t)(serviceOf(t, read(t, "as3.json", as3.Parse)).ServerTLS())
	block, _ := value.Object()
	tls, ok := document.As[as3.TLSServer](block)
	if !ok {
		t.Fatalf("the service has %v", value)
	}
	entries := must[[]as3.TLSServerCertificates](t)(tls.Certificates())
	certificate := must[as3.Certificate](t)(entries[0].Certificate().Object())
	key := must[document.Value](t)(certificate.PrivateKey())
	if key.Text() != "fixture-hush-key" || !key.Secret() {
		t.Error("the key has another text")
	}
	for _, format := range []string{"%v", "%+v", "%#v", "%s"} {
		if shown := fmt.Sprintf(format, key) + fmt.Sprintf(format, certificate); strings.Contains(shown, "hush") {
			t.Errorf("%s shows the secret", format)
		}
	}
	users := certificate.Node().UsedBy()
	if len(users) != 1 || users[0].Object != entries[0] || users[0].Path != "/shop/web/tls/certificates/0/certificate" {
		t.Errorf("the certificate has the users %v", users)
	}
}

func TestTheObjectsHaveTheirNamesAndClasses(t *testing.T) {
	declaration := read(t, "as3.json", as3.Parse)
	root := must[as3.Adc](t)(document.Root[as3.Adc](declaration))
	var found []string
	for _, tenant := range document.Of[as3.Tenant](must[document.Objects](t)(root.Objects())) {
		for _, application := range document.Of[as3.Application](must[document.Objects](t)(tenant.Objects())) {
			for name, pool := range document.Of[as3.Pool](must[document.Objects](t)(application.Objects())) {
				found = append(found, name+" "+pool.String())
			}
		}
	}
	if !slices.Equal(found, []string{"pool /shop/web/pool"}) {
		t.Errorf("found %q", found)
	}
	pools := maps.Collect(document.All[as3.Pool](declaration))
	linked := must[as3.Pool](t)(serviceOf(t, declaration).Pool().Object())
	if linked != pools["/shop/web/pool"] {
		t.Error("the link leads to another pool")
	}
	if _, err := document.Get[as3.Pool](declaration, "/shop/web/service"); code(t, err) != "bigip.document.type" {
		t.Error(err)
	}
	if _, err := document.Get[as3.Pool](declaration, "/shop/none"); !errors.Is(err, bigip.ErrNotFound) {
		t.Error(err)
	}

	// A word, and then a block with one class of many.
	monitors := must[[]document.Value](t)(linked.Monitors())
	if monitors[0].Text() != "http" {
		t.Errorf("the first monitor is %v", monitors[0])
	}
	object, _ := monitors[1].Object()
	health, ok := object.(as3.MonitorHTTP)
	if !ok || must[string](t)(health.Receive()) != "ok" {
		t.Errorf("the second monitor is %T", object)
	}
	if base, ok := document.As[as3.Monitor](object); !ok || base != health.Monitor {
		t.Error("a variant fits its class")
	}
}

func TestEachValueHasItsType(t *testing.T) {
	declaration := read(t, "as3.json", as3.Parse)
	service := serviceOf(t, declaration)
	addresses, _ := must[document.Value](t)(service.VirtualAddresses()).List()
	if network, ok := addresses[1].Network(); !ok || network.Bits != 128 {
		t.Errorf("the second address is %v", addresses[1])
	}
	if port, ok := must[document.Value](t)(service.VirtualPort()).Integer(); !ok || port != 443 {
		t.Errorf("the port is %d", port)
	}
	pool := must[as3.Pool](t)(service.Pool().Object())
	mode := must[as3.PoolLoadBalancingMode](t)(pool.LoadBalancingMode())
	if mode != as3.PoolLoadBalancingModeLeastConnectionsMember || !mode.Known() {
		t.Errorf("the mode is %s", mode)
	}
	if _, err := pool.Label(); !errors.Is(err, objects.ErrNotSet) {
		t.Error(err)
	}
	if must[int64](t)(pool.MinimumMembersActive()) != 1 || pool.Node().Has("minimumMembersActive") {
		t.Error("the property has its default")
	}
	for _, controls := range document.All[as3.Controls](declaration) {
		if when, err := controls.ArchiveTimestamp(); err != nil || when.Unix() != 1798137000 {
			t.Error(when, err)
		}
	}
	if _, err := service.PolicyWAF().Object(); !errors.Is(err, objects.ErrNotSet) {
		t.Error(err)
	}
	if _, err := (as3.Pool{}).Label(); code(t, err) != "bigip.go.object" {
		t.Error(err)
	}
}

func TestALinkToTheDeviceFindsItsObject(t *testing.T) {
	ctx := context.Background()
	value := must[document.Value](t)(serviceOf(t, read(t, "as3.json", as3.Parse)).ProfileHTTP())
	device, ok := value.Device()
	if !ok || device.Path != "/Common/http" || !slices.Equal(device.Kinds, []string{"ltm/profile/http"}) {
		t.Fatalf("the link leads to %v", device)
	}
	file := must[*native.Connection](t)(native.File("../../../fixtures/checkout.scf"))
	defer file.Close()
	adaptor := must[*native.Adaptor](t)(native.Open(ctx, native.Drivers{"backup": {native.ArchiveDriver{Connection: file}}}, native.Providers{}))
	defer adaptor.Close()
	backup := must[*native.Device](t)(adaptor.Device("backup"))
	defer backup.Close()
	view := must[*native.View](t)(backup.Load(ctx, native.LoadOptions{Kinds: []string{objects.KindLTMPool}}))
	if _, err := device.Find(view); code(t, err) != "bigip.view.not-loaded" {
		t.Error(err)
	}
	pools := must[[]objects.LTMPool](t)(objects.All[objects.LTMPool](view))
	found, err := document.DeviceLink{Path: pools[0].Name(), Kinds: []string{objects.KindLTMPool}}.Find(view)
	if err != nil || found != objects.Object(pools[0]) {
		t.Error(found, err)
	}
}

func TestAFaultIsAnErrorAtTheRead(t *testing.T) {
	faults := read(t, "do-faults.json", onboarding.Parse)
	for path, want := range map[string]string{
		"/Common/wrong-type": "bigip.document.type", "/Common/no-value": "bigip.document.no-object",
	} {
		vlan := must[onboarding.VLAN](t)(document.Get[onboarding.VLAN](faults, path))
		if _, err := vlan.Tag(); code(t, err) != want {
			t.Error(err)
		}
	}
	if _, err := onboarding.Parse([]byte(`{"passphrase": "hush`)); code(t, err) != "bigip.call.argument" {
		t.Error(err)
	}
}

func TestABlockGivesTheNativeObjectsThatItSets(t *testing.T) {
	declaration := read(t, "do.json", onboarding.Parse)
	own := must[onboarding.SelfIP](t)(document.Get[onboarding.SelfIP](declaration, "/Common/internal-self"))
	address := must[objects.NetSelf](t)(own.Object())
	vlan := must[onboarding.VLAN](t)(document.Get[onboarding.VLAN](declaration, "/Common/internal"))
	native := must[objects.NetVLAN](t)(vlan.Object())
	if linked := must[objects.Object](t)(address.VLAN()); linked != objects.Object(native) {
		t.Errorf("the address is on %v", linked)
	}
	if tag := must[objects.Number](t)(native.Tag()); tag != objects.Int(4094) {
		t.Errorf("the tag is %v", tag)
	}
	interfaces := must[[]onboarding.VLANInterfaces](t)(vlan.Interfaces())
	if port, _ := interfaces[0].Name().Device(); port.Path != "1.1" {
		t.Errorf("the interface is %v", port)
	}
	root := must[onboarding.Device](t)(document.Root[onboarding.Device](declaration))
	view, err := root.View()
	if err != nil {
		t.Fatal(err)
	}
	if all := must[[]objects.NetVLAN](t)(objects.All[objects.NetVLAN](view)); len(all) != 2 {
		t.Errorf("the document sets %v", all)
	}

	// The name of a community is a secret, so its object has another name.
	for _, community := range document.All[onboarding.SNMPCommunity](read(t, "do-faults.json", onboarding.Parse)) {
		object := must[objects.SysSNMPCommunities](t)(community.Object())
		if object.Name() != "/Common/hidden-1" || strings.Contains(community.String(), "hush") {
			t.Errorf("the community is %v", object)
		}
	}
}

func TestAResourceIsAnObjectOfItsNativeKind(t *testing.T) {
	declared := read(t, "declared.json", declarativeapi.Parse)
	first := must[declarativeapi.Resource](t)(document.Get[declarativeapi.Resource](declared, "/resources/0"))
	server, ok := must[objects.Object](t)(first.Object()).(objects.LTMVirtual)
	if !ok || must[objects.LTMPool](t)(server.DefaultPool()).Name() != "/Store/shop/web" {
		t.Errorf("the resource is %v", server)
	}
	second := must[declarativeapi.Resource](t)(document.Get[declarativeapi.Resource](declared, "/resources/1"))
	if _, err := second.Object(); code(t, err) != "bigip.declared.kind" {
		t.Error(err)
	}
}

func TestADocumentCanBeOneObject(t *testing.T) {
	text := []byte(`{"class": "Monitor", "monitorType": "http"}`)
	monitor := must[as3.Monitor](t)(as3.ParseObject[as3.Monitor](text))
	if monitor.Node().Class() != "Monitor:http" {
		t.Errorf("the class is %s", monitor.Node().Class())
	}
	if _, err := as3.ParseObject[onboarding.VLAN](text); code(t, err) != "bigip.call.argument" {
		t.Error(err)
	}
	vlan := must[onboarding.VLAN](t)(onboarding.ParseObject[onboarding.VLAN]([]byte(`{"class": "VLAN", "interfaces": []}`)))
	if _, err := vlan.Object(); code(t, err) != "bigip.call.argument" {
		t.Error(err)
	}
}
