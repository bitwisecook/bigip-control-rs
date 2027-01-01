// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native_test

import (
	"bytes"
	"context"
	"crypto/sha256"
	"errors"
	"io"
	"net/http"
	"testing"

	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

type ucsStaging struct {
	bytes.Buffer
	flushes int
	short   bool
}

func (stage *ucsStaging) Write(part []byte) (int, error) {
	if stage.short {
		return 0, nil
	}
	return stage.Buffer.Write(part)
}

func (stage *ucsStaging) Flush() error {
	stage.flushes++
	return nil
}

func TestDownloadEncryptedUCS(t *testing.T) {
	const payload = "\214verified archive body tail"
	const version = `{"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.4"},"Build":{"description":"0.0.3"}}}}}}`
	identity := profile.DeviceIdentity{Member: "machineId:edge", Version: "21.1.0.4", Build: "0.0.3"}
	request := native.EncryptedUCSRequest{Device: identity, Name: "reviewed.ucs", Size: uint64(len(payload)), SHA256: sha256.Sum256([]byte(payload))}

	for _, test := range []struct {
		name      string
		short     bool
		changed   bool
		downloads int
	}{
		{name: "verified", downloads: 2},
		{name: "short staging write", short: true, downloads: 1},
		{name: "digest mismatch", changed: true, downloads: 2},
	} {
		t.Run(test.name, func(t *testing.T) {
			downloads := 0
			exchange := transport.ExchangeFunc(func(_ context.Context, req *transport.Request) (*transport.Response, error) {
				if req.Method != "GET" {
					return nil, errors.New("expected a read request")
				}
				switch req.Target {
				case "/mgmt/tm/auth/user/ucs-reader":
					return &transport.Response{Status: 200, Body: []byte(`{"partitionAccess":[{"name":"all-partitions","role":"admin"}]}`)}, nil
				case "/mgmt/tm/sys/version":
					return &transport.Response{Status: 200, Body: []byte(version)}, nil
				case "/mgmt/tm/cm/device":
					return &transport.Response{Status: 200, Body: []byte(`{"items":[{"selfDevice":true,"machineId":"edge"}]}`)}, nil
				case "/mgmt/shared/file-transfer/ucs-downloads/reviewed.ucs":
					downloads++
					switch {
					case downloads == 1 && req.Header.Get("Content-Range") == "0-26/0":
						return &transport.Response{Status: 200, Header: http.Header{"Content-Range": {"0-21/27"}}, Body: []byte(payload[:22])}, nil
					case downloads == 2 && req.Header.Get("Content-Range") == "22-26/0":
						tail := payload[22:]
						if test.changed {
							tail = " fail"
						}
						return &transport.Response{Status: 200, Header: http.Header{"Content-Range": {"22-26/27"}}, Body: []byte(tail)}, nil
					}
				}
				t.Errorf("unexpected UCS request: %s", req.Target)
				return nil, errors.New("unexpected fixture request")
			})
			conn := connection(t)(native.Exchange(exchange, true))
			login := connection(t)(conn.WithAccount("ucs-reader"))
			adaptor, device := open(t, native.Drivers{"east-a": {native.RestDriver{Connection: login}}}, native.Providers{})
			defer adaptor.Close()
			defer device.Close()

			stage := &ucsStaging{short: test.short}
			got, err := device.DownloadEncryptedUCS(context.Background(), request, 4096, stage)
			if downloads != test.downloads {
				t.Fatalf("downloaded %d parts, want %d (error %v)", downloads, test.downloads, err)
			}
			if test.short || test.changed {
				if err == nil || got != (native.EncryptedUCSReceipt{}) || stage.flushes != 0 ||
					(test.short && !errors.Is(err, io.ErrShortWrite)) {
					t.Fatalf("expected unverified staging, got %+v, %v, %d flushes", got, err, stage.flushes)
				}
				return
			}
			if err != nil || got.Device != identity || got.Size != request.Size || got.SHA256 != request.SHA256 ||
				stage.String() != payload || stage.flushes != 1 {
				t.Fatalf("verified download: %+v, %v, %d staged bytes, %d flushes", got, err, stage.Len(), stage.flushes)
			}
		})
	}
}
