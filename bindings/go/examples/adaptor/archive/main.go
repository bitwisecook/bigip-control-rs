// SPDX-License-Identifier: MIT

package main

import (
	"context"
	"fmt"
	"log"
	"os"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

func must[T any](result T, err error) T {
	if err != nil {
		log.Fatal(err)
	}
	return result
}

func main() {
	if len(os.Args) < 3 {
		log.Fatal("usage: archive scf|ucs|qkview path [folder]")
	}
	format := transport.ArchiveFormat(os.Args[1])
	if format != transport.SCF && format != transport.UCS && format != transport.QKView {
		log.Fatal("expected scf, ucs or qkview")
	}
	folder := "/Tenant/App"
	if len(os.Args) > 3 {
		folder = os.Args[3]
	}
	ctx := context.Background()
	appliance := adaptor.New((bigip.Client{}), "fixture", transport.Archive(os.Args[2], format))
	virtual := must(appliance.VirtualServer(folder + "/checkout"))
	fmt.Println(must(virtual.Destination(ctx)))
	pool := must(virtual.Pool(ctx))
	if pool == nil {
		log.Fatalf("%s has no default pool", virtual.Path())
	}
	fmt.Println(pool.Path())
	rule := must(virtual.Rules(ctx))[0]
	fmt.Println(rule.Path())
	fmt.Println(must(rule.Source(ctx)))
	fmt.Println(must(pool.ConfiguredEndpoints(ctx))[0])
	member := must(pool.Members(ctx))[0]
	fmt.Println(member.Name)
	fmt.Println(member.Endpoint)
	fmt.Println(must(pool.MonitorPolicy(ctx)).Mode)
	monitor := must(pool.Monitors(ctx))[0]
	fmt.Println(must(monitor.Type(ctx)))
	fmt.Println(must(monitor.Interval(ctx)))
	fmt.Println(must(monitor.Timeout(ctx)))
	wideIP := must(appliance.WideIP(folder + "/checkout.example.test"))
	dnsPool := must(wideIP.Pools(ctx))[0]
	fmt.Println(dnsPool.Path())
	fmt.Println(must(wideIP.RecordType(ctx)))
	fmt.Println(must(dnsPool.RecordType(ctx)))
	fmt.Println(must(dnsPool.MemberNames(ctx))[0])
	omitted := must(appliance.VirtualServer(folder + "/without-rules"))
	fmt.Println(must(omitted.Observe(ctx, "rule_paths")).Observation.State)
}
