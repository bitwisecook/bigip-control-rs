// SPDX-License-Identifier: MIT

// Command driver reads a pool and writes a secret through a transport of its own.
//
// Use a transport of your own if your company has a proxy or a special login. The program
// writes the password of a monitor to the device. Set BIGIP_HOST, BIGIP_USERNAME,
// BIGIP_PASSWORD, BIGIP_JOURNAL and SHOP_ with the name of the secret, then run:
//
//	go run ./transport/driver /Common/backend /Common/shop monitor-password
package main

import (
	"bytes"
	"cmp"
	"context"
	"crypto/tls"
	"crypto/x509"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/url"
	"os"
	"strconv"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/secret"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

// account adds the credentials of one device to each request.
type account struct {
	username, password string
	next               http.RoundTripper
}

func (account account) RoundTrip(request *http.Request) (*http.Response, error) {
	// A RoundTripper must not change its request, thus change a copy.
	request = request.Clone(request.Context())
	if request.Header.Get("Authorization") == "" {
		request.SetBasicAuth(account.username, account.password)
	}
	request.Header.Set("User-Agent", "shop-release/1")
	return account.next.RoundTrip(request)
}

func run(ctx context.Context, pool, monitor, name string) error {
	// Prepare the address of the device.
	host := os.Getenv("BIGIP_HOST")
	port, err := strconv.ParseUint(cmp.Or(os.Getenv("BIGIP_REST_PORT"), "443"), 10, 16)
	if err != nil {
		return err
	}
	authority := net.JoinHostPort(host, strconv.FormatUint(port, 10))

	// The journal keeps the state of each change, for a recovery after a crash.
	journal := os.Getenv("BIGIP_JOURNAL")
	if journal == "" {
		return errors.New("set BIGIP_JOURNAL to a journal directory")
	}

	// Trust the certificate authority in the file, or those of this computer.
	var roots *x509.CertPool
	if path := os.Getenv("BIGIP_CA_FILE"); path != "" {
		pem, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		roots = x509.NewCertPool()
		if !roots.AppendCertsFromPEM(pem) {
			return errors.New("BIGIP_CA_FILE contains no certificates")
		}
	}
	carrier := &http.Transport{TLSClientConfig: &tls.Config{RootCAs: roots}}
	defer carrier.CloseIdleConnections()
	client := account{
		username: os.Getenv("BIGIP_USERNAME"),
		password: os.Getenv("BIGIP_PASSWORD"),
		next:     carrier,
	}

	// The library gives each request to this function, and gets the reply from it.
	exchange := transport.ExchangeFunc(func(ctx context.Context, request *transport.Request) (*transport.Response, error) {
		// The target must be a path on the device. Refuse an address of another host, because the
		// request has the password.
		target, err := url.ParseRequestURI(request.Target)
		if err != nil || target.IsAbs() || target.Host != "" {
			return nil, errors.New("expected a relative iControl REST target")
		}
		target.Scheme, target.Host = "https", authority
		httpRequest, err := http.NewRequestWithContext(ctx, request.Method, target.String(), bytes.NewReader(request.Body))
		if err != nil {
			return nil, err
		}
		httpRequest.Header = request.Header.Clone()
		if httpRequest.Header == nil {
			httpRequest.Header = make(http.Header)
		}

		// Do not let the HTTP client send the request again. Only the library knows if a second
		// write is safe.
		httpRequest.GetBody = nil

		// An error here tells the library that it does not know if the device got the request.
		response, err := client.RoundTrip(httpRequest)
		if err != nil {
			return nil, err
		}
		defer response.Body.Close()
		body, err := io.ReadAll(response.Body)
		if err != nil {
			return nil, err
		}
		return &transport.Response{Status: response.StatusCode, Header: response.Header, Body: body}, nil
	})

	// The value true tells that this transport verifies the certificate of the device. Without
	// it, the library sends no secret.
	connection, err := native.Exchange(exchange, true)
	if err != nil {
		return err
	}
	defer connection.Close()

	// From here, the program is the same as with the transport of the library.
	site, err := native.Open(ctx, native.Drivers{"site": {native.RestDriver{Connection: connection}}}, native.Providers{
		Journal: journal,
		Secrets: secret.EnvSecretResolver{Prefix: "SHOP_"},
	})
	if err != nil {
		return err
	}
	defer site.Close()
	device, err := site.Device("site")
	if err != nil {
		return err
	}
	defer device.Close()
	poolKey, err := device.Key("ltm/pool", pool)
	if err != nil {
		return err
	}

	// Read the pool with its members.
	view, err := device.Load(ctx, native.LoadOptions{Keys: []native.Key{poolKey}})
	if err != nil {
		return err
	}
	defer view.Close()
	backend, ok := view.Get(poolKey)
	if !ok || backend.Presence() != native.Present {
		return fmt.Errorf("pool %s is unavailable", pool)
	}

	// Show the number of members that the device has for this pool.
	fmt.Printf("%s has %d members\n", pool, len(backend.Parts()))

	key, err := device.Key("ltm/monitor/http", monitor)
	if err != nil {
		return err
	}

	// Start a change of the monitor. It has only the name of the secret, and not the value.
	tx, err := device.Transaction("")
	if err != nil {
		return err
	}
	defer tx.Close()
	if err := tx.Secret(key, []string{"password"}, secret.SecretToken{Secret: name}); err != nil {
		return err
	}

	// BIG-IP does not show the old password, thus nothing can restore it. Accept this.
	if err := tx.AcceptIrreversible(); err != nil {
		return err
	}

	// Write to the device, and wait for the result.
	outcome, err := tx.Commit(ctx)
	if err != nil {
		return err
	}
	defer outcome.Close()
	if outcome.Committed() {
		fmt.Printf("password of ltm monitor http %s: committed\n", monitor)
	} else {
		fmt.Printf("password of ltm monitor http %s: unchanged\n", monitor)
	}
	return nil
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 4 {
		log.Fatal("usage: driver POOL HTTP_MONITOR SECRET")
	}

	// Stop the program if it takes more than one minute.
	ctx, stop := context.WithTimeout(context.Background(), time.Minute)
	defer stop()
	if err := run(ctx, os.Args[1], os.Args[2], os.Args[3]); err != nil {
		// The code of an error is stable, thus a script can use it.
		var problem *bigip.Error
		if errors.As(err, &problem) {
			log.Fatalf("%s: %v", problem.Code, err)
		}
		log.Fatal(err)
	}
}
