// SPDX-License-Identifier: MIT

// Command driver reads a pool and writes a secret through a transport of its
// own.
package main

import (
	"cmp"
	"context"
	"crypto/tls"
	"errors"
	"fmt"
	"log"
	"net/http"
	"os"
	"strconv"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	_ "github.com/bitwisecook/bigip-control-rs/bindings/go/native"
)

// account adds the credentials of one device to each request.
type account struct {
	username, password string
	next               http.RoundTripper
}

func (account account) RoundTrip(request *http.Request) (*http.Response, error) {
	request = request.Clone(request.Context())
	request.SetBasicAuth(account.username, account.password)
	request.Header.Set("User-Agent", "shop-release/1")
	return account.next.RoundTrip(request)
}

func run(ctx context.Context, pool, monitor, secret string) error {
	host := os.Getenv("BIGIP_HOST")
	port, err := strconv.ParseUint(cmp.Or(os.Getenv("BIGIP_REST_PORT"), "443"), 10, 16)
	if err != nil {
		return err
	}
	insecure := host == "127.0.0.1" && os.Getenv("BIGIP_REST_TEST_INSECURE") == "1"
	driver := bigip.RESTOver(host, account{
		username: os.Getenv("BIGIP_USERNAME"),
		password: os.Getenv("BIGIP_PASSWORD"),
		next:     &http.Transport{TLSClientConfig: &tls.Config{InsecureSkipVerify: insecure}},
	})
	driver.Port = uint16(port)
	// The transport verifies the certificate. Only a test fixture on this host turns it off.
	driver.TransportVerifiesTLS = true
	// The secret checkout-probe is in SHOP_CHECKOUT_PROBE.
	driver.Secrets = bigip.EnvSecretResolver{Prefix: "SHOP_"}
	adaptor := bigip.Client{}.Adaptor("site", driver)

	backend, err := adaptor.Pool(pool)
	if err != nil {
		return err
	}
	members, err := backend.Members(ctx)
	if err != nil {
		return err
	}
	fmt.Printf("%s has %d members\n", pool, len(members))
	state, err := adaptor.WriteSecret(ctx, "ltm monitor http", monitor, "password", bigip.SecretToken{Secret: secret})
	if err != nil {
		return err
	}
	fmt.Printf("password of ltm monitor http %s: %s\n", monitor, state)
	return nil
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 4 {
		log.Fatal("usage: driver POOL HTTP_MONITOR SECRET")
	}
	ctx, stop := context.WithTimeout(context.Background(), time.Minute)
	defer stop()
	err := run(ctx, os.Args[1], os.Args[2], os.Args[3])
	var failed *bigip.SecretError
	if errors.As(err, &failed) {
		log.Fatalf("%s: %v", failed.Reason, failed)
	} else if err != nil {
		log.Fatal(err)
	}
}
