// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package objects_test

import (
	"context"
	"errors"
	"slices"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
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

func load(t *testing.T, options native.LoadOptions) *native.View {
	t.Helper()
	return loadFrom(t, "../../../fixtures/tls-path/backup.ucs", options)
}

func loadFrom(t *testing.T, archive string, options native.LoadOptions) *native.View {
	t.Helper()
	file := must[*native.Connection](t)(native.File(archive))
	t.Cleanup(func() { _ = file.Close() })
	drivers := native.Drivers{"backup": {native.ArchiveDriver{Connection: file}}}
	adaptor := must[*native.Adaptor](t)(native.Open(context.Background(), drivers, native.Providers{}))
	t.Cleanup(func() { _ = adaptor.Close() })
	device := must[*native.Device](t)(adaptor.Device("backup"))
	t.Cleanup(func() { _ = device.Close() })
	return must[*native.View](t)(device.Load(context.Background(), options))
}

func shop(t *testing.T) *native.View {
	t.Helper()
	return load(t, native.LoadOptions{
		Kinds:  []string{objects.KindLTMVirtual},
		Follow: []string{"profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"},
	})
}

type pair struct {
	certificate objects.SysFileSSLCert
	key         objects.SysFileSSLKey
}

func pairs(t *testing.T, server objects.LTMVirtual) []pair {
	t.Helper()
	var found []pair
	for profile, err := range objects.Of[objects.LTMProfileClientSSL](server.Profiles()).All() {
		if err != nil {
			t.Fatal(err)
		}
		for _, entry := range must[objects.Parts[objects.LTMProfileClientSSLCertKeyChain]](t)(profile.CertKeyChain()).All() {
			found = append(found, pair{
				must[objects.SysFileSSLCert](t)(entry.Cert()),
				must[objects.SysFileSSLKey](t)(entry.Key()),
			})
		}
	}
	return found
}

// The path of James: from a virtual server to its certificate and its key.
func TestAVirtualServerLeadsToItsCertificateAndKey(t *testing.T) {
	view := shop(t)
	for name, want := range map[string]struct {
		serial string
		match  bool
	}{
		"/Shop/checkout": {"4A0FC301", true},
		"/Shop/mismatch": {"9B21", false},
	} {
		server := must[objects.LTMVirtual](t)(objects.Get[objects.LTMVirtual](view, name))
		found := pairs(t, server)
		if len(found) != 1 {
			t.Fatalf("%s has %d pairs", name, len(found))
		}
		certificate, key := found[0].certificate, found[0].key
		if serial := must[string](t)(certificate.SerialNumber()); serial != want.serial {
			t.Errorf("%s: serial number %s", name, serial)
		}
		if match := must[bool](t)(certificate.Matches(key)); match != want.match {
			t.Errorf("%s: match %v", name, match)
		}
		if expires := must[time.Time](t)(certificate.NotAfter()); expires.Before(time.Now()) {
			t.Errorf("%s: expires %v", name, expires)
		}
	}
}

func TestAKeyWithAPassphraseGivesAnError(t *testing.T) {
	server := must[objects.LTMVirtual](t)(objects.Get[objects.LTMVirtual](shop(t), "/Shop/locked"))
	found := pairs(t, server)[0]
	_, err := found.certificate.Matches(found.key)
	var problem *bigip.Error
	if !errors.As(err, &problem) || problem.Code == "" {
		t.Fatalf("got %v", err)
	}
}

func TestACertificateKnowsItsUsers(t *testing.T) {
	server := must[objects.LTMVirtual](t)(objects.Get[objects.LTMVirtual](shop(t), "/Shop/checkout"))
	certificate := pairs(t, server)[0].certificate
	users := must[objects.Users](t)(certificate.UsedBy())
	if len(users.Users) == 0 {
		t.Fatal("nothing uses the certificate")
	}
	for _, user := range users.Users {
		if user.Field != "cert" {
			t.Errorf("the field is %s", user.Field)
		}
		if _, ok := user.Owner().(objects.LTMProfileClientSSL); !ok {
			t.Errorf("the owner is %v", user.Owner())
		}
	}
}

func TestAnObjectIsComparable(t *testing.T) {
	view := shop(t)
	one := must[objects.LTMVirtual](t)(objects.Get[objects.LTMVirtual](view, "/Shop/checkout"))
	servers := must[[]objects.LTMVirtual](t)(objects.All[objects.LTMVirtual](view))
	if len(servers) != 3 || !slices.Contains(servers, one) {
		t.Fatalf("got %v", servers)
	}
	profile := must[[]objects.LTMProfileClientSSL](t)(objects.Of[objects.LTMProfileClientSSL](one.Profiles()).Slice())[0]
	for _, entry := range must[objects.Parts[objects.LTMProfileClientSSLCertKeyChain]](t)(profile.CertKeyChain()).All() {
		if parent, ok := entry.Parent(); !ok || parent != objects.Object(profile) {
			t.Errorf("the parent is %v", parent)
		}
	}
}

func TestAMissingObjectIsNotFound(t *testing.T) {
	if _, err := objects.Get[objects.LTMVirtual](shop(t), "/Shop/nothing"); !errors.Is(err, bigip.ErrNotFound) {
		t.Errorf("got %v", err)
	}
}

func TestAFieldThatIsNotSetIsAnError(t *testing.T) {
	server := must[objects.LTMVirtual](t)(objects.Get[objects.LTMVirtual](shop(t), "/Shop/checkout"))
	if _, err := server.Description(); !errors.Is(err, objects.ErrNotSet) {
		t.Errorf("got %v", err)
	}
	if _, err := server.DefaultPool(); !errors.Is(err, objects.ErrNotSet) {
		t.Errorf("got %v", err)
	}
	if _, err := server.DefaultPoolLink().Name(); !errors.Is(err, objects.ErrNotSet) {
		t.Errorf("got %v", err)
	}
	if reason := server.DefaultPoolLink().Reason(); reason != native.NotConfigured {
		t.Errorf("the reason is %q", reason)
	}
	var none objects.LTMVirtual
	if _, err := none.Description(); err == nil || errors.Is(err, objects.ErrNotSet) {
		t.Errorf("the zero value gave %v", err)
	}
}

func TestALinkShowsWhyItLeadsNowhere(t *testing.T) {
	view := load(t, native.LoadOptions{Kinds: []string{objects.KindLTMVirtual}})
	server := must[objects.LTMVirtual](t)(objects.Get[objects.LTMVirtual](view, "/Shop/checkout"))
	states := must[[]objects.Link[objects.Object]](t)(server.Profiles().States())
	if len(states) == 0 || must[string](t)(states[0].Name()) == "" || states[0].Reason() != native.NotLoaded {
		t.Fatalf("got %v", states)
	}
	if _, err := server.Profiles().Slice(); err == nil {
		t.Error("an object that was not read is no error")
	}
	if names := must[[]string](t)(server.Profiles().Names()); len(names) != len(states) {
		t.Errorf("got %v", names)
	}
}

func TestAClosedViewIsAnError(t *testing.T) {
	view := shop(t)
	server := must[objects.LTMVirtual](t)(objects.Get[objects.LTMVirtual](view, "/Shop/checkout"))
	_ = view.Close()
	if _, err := server.Profiles().Slice(); err == nil {
		t.Error("the links of a closed view gave no error")
	}
	if destination := must[string](t)(text(server.Destination())); destination == "" {
		t.Error("a closed view lost its fields")
	}
}

func text[T interface{ String() string }](value T, err error) (string, error) {
	return value.String(), err
}
