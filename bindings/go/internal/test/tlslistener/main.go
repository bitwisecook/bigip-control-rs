// SPDX-License-Identifier: MIT

// Runs the installed Go binding through the shared protected same-socket fixture.
package main

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"net/netip"
	"os"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/model"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
)

func check(ok bool, message string) {
	if !ok {
		panic(message)
	}
}

func must[T any](value T, err error) T {
	if err != nil {
		panic(err)
	}
	return value
}

func main() {
	check(len(os.Args) == 7 && os.Getenv("PATH") == "", "expected exact fixture inputs and an empty PATH")
	ctx := context.Background()
	endpoint := must(netip.ParseAddrPort(os.Args[1]))
	roots := [32]byte(must(hex.DecodeString(os.Args[3])))
	leaf := [32]byte(must(hex.DecodeString(os.Args[4])))
	https := must(native.HTTPS(os.Args[5], "reader", native.TLSOptions{CAFile: os.Args[6]}))
	defer https.Close()
	tmsh := must(native.ShellOverREST(https))
	defer tmsh.Close()
	driver := native.TmshDriver{Connection: tmsh}
	insecure := must(native.HTTPS(os.Args[5], "reader", native.TLSOptions{InsecureSkipVerify: true}))
	defer insecure.Close()
	unprotected := must(native.ShellOverREST(insecure))
	defer unprotected.Close()
	providers := native.Providers{Credentials: func(_ context.Context, _, account string) ([]byte, error) {
		check(account == "reader", "unexpected credential account")
		return []byte("fixture"), nil
	}}
	member := profile.DeviceIdentity{Member: "baseMac:02:00:00:00:00:01", Version: "21.1.0.4", Build: "0.0.3"}
	local := native.TCPListenerScope{VirtualServer: "/Common/listener", VirtualAddress: "/Common/addr"}
	floating := local
	floating.Owner = &native.TCPOwnerScope{Group: "/Common/floating", Local: "/Common/local",
		Members: []model.ObjectPath{"/Common/local", "/Common/peer"}}
	probe := native.TLSListenerProbe{Endpoint: endpoint, RouteDomain: 7, LeafSHA256: &leaf,
		TLS: native.TLSHandshakeOptions{VerificationName: "localhost", SNI: native.TLSSNISend,
			CAPEM: []byte(os.Args[2]), Timeout: 3 * time.Second}}

	named := must(driver.ObserveTLSListener(ctx, providers, member, local, probe))
	probe.TLS.SNI = native.TLSSNIOmit
	unnamed := must(driver.ObserveTLSListener(ctx, providers, member, floating, probe))
	probe.TLS.SNI = native.TLSSNISend

	refuse := func(target native.TmshDriver, code string) {
		_, err := target.ObserveTLSListener(ctx, providers, member, local, probe)
		var problem *bigip.Error
		check(errors.As(err, &problem) && problem.Code == code, fmt.Sprintf("expected %s, got %v", code, err))
	}
	refuse(driver, "bigip.connection.evidence")
	probe.LeafSHA256 = new([32]byte)
	refuse(driver, "bigip.tls.probe-evidence")
	refuse(native.TmshDriver{Connection: unprotected}, "bigip.connection.carrier")
	cancelled, cancel := context.WithCancel(ctx)
	cancel()
	_, err := driver.ObserveTLSListener(cancelled, providers, member, local, probe)
	check(errors.Is(err, context.Canceled), "a cancelled context was admitted")

	check(named.Handshake.SNI == native.TLSSNISend && unnamed.Handshake.SNI == native.TLSSNIOmit, "unexpected SNI results")
	for _, observed := range []native.TLSListenerObservation{named, unnamed} {
		check(observed.Handshake.TrustRootsSHA256 == roots && sha256.Sum256(observed.Handshake.LeafDER) == leaf,
			"TLS trust or leaf differs")
		check(observed.Peer == endpoint && observed.Handshake.Endpoint == endpoint &&
			observed.Handshake.VerifiedName == "localhost", "wrong TLS peer")
		sample := observed.Sample
		check(sample.Device == member && sample.Match == native.TCPUnique && sample.Count == 1, "wrong sample or member")
		check(sample.Query.Client == model.NewDestination(observed.Local.Addr(), observed.Local.Port()).In(7),
			"client tuple differs from live socket")
		check(sample.Query.Listener == model.NewDestination(observed.Peer.Addr(), observed.Peer.Port()).In(7),
			"listener tuple differs from live socket")
		row := sample.Connection
		check(row != nil && row.TranslatedSource == nil && row.Origin != nil &&
			row.Origin.Addr() == netip.MustParseAddr("198.51.100.20") && row.Origin.Port() == 8443, "unexpected server-side row")
	}
	fmt.Println("TLS listener attribution verified")
}
