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
	"runtime"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/adaptor/native"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/profile"
	"github.com/bitwisecook/bigip-control-rs/bindings/go/transport"
)

var rawOrigin = profile.RRDOrigin{
	Authority: "east",
	Device:    profile.DeviceIdentity{Member: "machineId:lab", Version: "21.1.0.4", Build: "0.0.3"},
	BootID:    "boot-one",
}

var rawRRD = append([]byte("RRD\x000003\x00"), bytes.Repeat([]byte{0, 0x7f, 0x80, 0xff}, 65536)...)

func rawRequest() profile.RRDArchiveRequest {
	return profile.RRDArchiveRequest{Dataset: profile.RRDConnections, MaxBytes: len(rawRRD)}
}

type archiveProvider struct {
	origin func(context.Context) (profile.RRDOrigin, error)
	copy   func(context.Context, profile.RRDOrigin, profile.RRDArchiveRequest, io.Writer) (profile.RRDReceipt, error)
}

func (p archiveProvider) Origin(ctx context.Context) (profile.RRDOrigin, error) {
	return p.origin(ctx)
}

func (p archiveProvider) Copy(ctx context.Context, expected profile.RRDOrigin, req profile.RRDArchiveRequest, out io.Writer) (profile.RRDReceipt, error) {
	return p.copy(ctx, expected, req, out)
}

func goodArchive() archiveProvider {
	return archiveProvider{
		origin: func(context.Context) (profile.RRDOrigin, error) { return rawOrigin, nil },
		copy: func(_ context.Context, expected profile.RRDOrigin, req profile.RRDArchiveRequest, out io.Writer) (profile.RRDReceipt, error) {
			if expected != rawOrigin || req.Dataset != profile.RRDConnections {
				return profile.RRDReceipt{}, errors.New("wrong requested RRD")
			}
			for offset := 0; offset < len(rawRRD); offset += 16384 {
				end := min(offset+16384, len(rawRRD))
				n, err := out.Write(rawRRD[offset:end])
				if err != nil {
					return profile.RRDReceipt{}, err
				}
				if n != end-offset {
					return profile.RRDReceipt{}, io.ErrShortWrite
				}
			}
			return profile.RRDReceipt{Origin: expected, Dataset: req.Dataset, Consistency: profile.RRDCoordinatedRead,
				Length: len(rawRRD), SHA256: sha256.Sum256(rawRRD)}, nil
		},
	}
}

func rawArchiveDevice(t *testing.T) *native.Device {
	t.Helper()
	conn := over(t, &answering{before: func(_ *transport.Request) (*transport.Response, error) {
		t.Error("the archive read used the configured REST driver instead of the provider")
		return nil, errors.New("unexpected REST request")
	}})
	adaptor, err := native.Open(context.Background(), native.Drivers{"east": {native.RestDriver{Connection: conn}}}, native.Providers{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = adaptor.Close() })
	device, err := adaptor.Device("east")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = device.Close() })
	return device
}

func TestNativeRRDArchiveOwnsVerifiedBytes(t *testing.T) {
	device := rawArchiveDevice(t)
	provider := goodArchive()
	var origins, copies int
	var retained io.Writer
	copy := provider.copy
	provider.origin = func(context.Context) (profile.RRDOrigin, error) {
		origins++
		return rawOrigin, nil
	}
	provider.copy = func(ctx context.Context, expected profile.RRDOrigin, req profile.RRDArchiveRequest, out io.Writer) (profile.RRDReceipt, error) {
		copies++
		retained = out
		// In-flight native references must outlive the owner's Close.
		if err := device.Close(); err != nil {
			return profile.RRDReceipt{}, err
		}
		return copy(ctx, expected, req, out)
	}
	archive, err := device.RRDArchive(context.Background(), rawOrigin, rawRequest(), provider)
	if err != nil {
		t.Fatal(err)
	}
	if origins != 2 || copies != 1 || archive.Receipt.Origin != rawOrigin ||
		archive.Receipt.SHA256 != sha256.Sum256(rawRRD) ||
		archive.Receipt.Consistency != profile.RRDCoordinatedRead || !bytes.Equal(archive.Bytes, rawRRD) {
		t.Fatalf("wrong archive evidence: %+v; origins %d, copies %d", archive.Receipt, origins, copies)
	}
	if n, err := retained.Write([]byte("late")); n != 0 || !errors.Is(err, io.ErrClosedPipe) {
		t.Fatalf("expired writer returned (%d, %v)", n, err)
	}
}

func TestNativeRRDArchiveRefusesBeforeCopy(t *testing.T) {
	device := rawArchiveDevice(t)
	provider := goodArchive()
	var reads atomic.Int32
	provider.origin = func(context.Context) (profile.RRDOrigin, error) {
		reads.Add(1)
		return rawOrigin, nil
	}
	wrong := rawOrigin
	wrong.Authority = "other"
	var problem *bigip.Error
	if _, err := device.RRDArchive(context.Background(), wrong, rawRequest(), provider); !errors.As(err, &problem) ||
		problem.Code != "bigip.device.identity-changed" || reads.Load() != 0 {
		t.Fatalf("foreign authority accessed provider: %v, reads %d", err, reads.Load())
	}
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := device.RRDArchive(ctx, rawOrigin, rawRequest(), provider); !errors.Is(err, context.Canceled) || reads.Load() != 0 {
		t.Fatalf("cancelled call accessed provider: %v, reads %d", err, reads.Load())
	}
	request := rawRequest()
	request.MaxBytes = 0
	if _, err := device.RRDArchive(context.Background(), rawOrigin, request, provider); !errors.Is(err, bigip.ErrInvalid) || reads.Load() != 0 {
		t.Fatalf("zero limit accessed provider: %v, reads %d", err, reads.Load())
	}
}

func TestNativeRRDArchiveRejectsUnprovedResults(t *testing.T) {
	device := rawArchiveDevice(t)
	for _, test := range []struct {
		name, code string
		mutate     func(*archiveProvider, *profile.RRDArchiveRequest)
	}{
		{"byte cap", "bigip.rrd.archive-size", func(_ *archiveProvider, request *profile.RRDArchiveRequest) { request.MaxBytes-- }},
		{"late reboot", "bigip.device.identity-changed", func(p *archiveProvider, _ *profile.RRDArchiveRequest) {
			var observed int
			p.origin = func(context.Context) (profile.RRDOrigin, error) {
				observed++
				origin := rawOrigin
				if observed == 2 {
					origin.BootID = "boot-two"
				}
				return origin, nil
			}
		}},
		{"wrong digest", "bigip.rrd.archive-receipt", func(p *archiveProvider, _ *profile.RRDArchiveRequest) {
			produce := p.copy
			p.copy = func(ctx context.Context, expected profile.RRDOrigin, req profile.RRDArchiveRequest, out io.Writer) (profile.RRDReceipt, error) {
				receipt, err := produce(ctx, expected, req, out)
				receipt.SHA256[0] ^= 0xff
				return receipt, err
			}
		}},
		{"provider panic", "bigip.rrd.archive-provider", func(p *archiveProvider, _ *profile.RRDArchiveRequest) {
			p.origin = func(context.Context) (profile.RRDOrigin, error) { panic("opaque-provider-panic") }
		}},
		{"provider exits", "bigip.rrd.archive-provider", func(p *archiveProvider, _ *profile.RRDArchiveRequest) {
			p.copy = func(context.Context, profile.RRDOrigin, profile.RRDArchiveRequest, io.Writer) (profile.RRDReceipt, error) {
				runtime.Goexit()
				panic("unreachable")
			}
		}},
	} {
		t.Run(test.name, func(t *testing.T) {
			provider, request := goodArchive(), rawRequest()
			test.mutate(&provider, &request)
			result, err := device.RRDArchive(context.Background(), rawOrigin, request, provider)
			var problem *bigip.Error
			if !errors.As(err, &problem) || problem.Code != test.code || len(result.Bytes) != 0 ||
				strings.Contains(err.Error(), "opaque-provider-panic") {
				t.Fatalf("wanted %s and no bytes, got %v and %d bytes", test.code, err, len(result.Bytes))
			}
		})
	}
}

func TestNativeRRDArchivePreservesProviderCause(t *testing.T) {
	device := rawArchiveDevice(t)
	provider := goodArchive()
	cause := errors.New("private-provider-error")
	provider.origin = func(context.Context) (profile.RRDOrigin, error) { return profile.RRDOrigin{}, cause }
	_, err := device.RRDArchive(context.Background(), rawOrigin, rawRequest(), provider)
	var problem *bigip.Error
	if !errors.Is(err, cause) || !errors.As(err, &problem) || problem.Code != "bigip.rrd.archive-provider" ||
		strings.Contains(err.Error(), cause.Error()) {
		t.Fatalf("provider cause or SDK error was not preserved: %v", err)
	}
}

func TestNativeRRDArchiveCancelsWhileProviderWaits(t *testing.T) {
	device := rawArchiveDevice(t)
	provider := goodArchive()
	started := make(chan struct{})
	release := make(chan struct{})
	late := make(chan error, 1)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	provider.copy = func(_ context.Context, _ profile.RRDOrigin, _ profile.RRDArchiveRequest, out io.Writer) (profile.RRDReceipt, error) {
		close(started)
		<-release
		_, err := out.Write([]byte("late"))
		late <- err
		return profile.RRDReceipt{}, err
	}
	reply := make(chan error, 1)
	go func() {
		archive, err := device.RRDArchive(ctx, rawOrigin, rawRequest(), provider)
		if len(archive.Bytes) != 0 {
			t.Error("cancelled operation returned bytes")
		}
		reply <- err
	}()
	defer close(release)
	select {
	case <-started:
	case err := <-reply:
		t.Fatalf("returned before copy: %v", err)
	case <-time.After(5 * time.Second):
		t.Fatal("snapshot copy did not start")
	}
	cancel()
	select {
	case err := <-reply:
		if !errors.Is(err, context.Canceled) {
			t.Errorf("cancelled copy returned %v", err)
		}
	case <-time.After(5 * time.Second):
		t.Error("copy pinned the native callback after cancellation")
	}
	// Release the worker only after proving the native wait already returned.
	release <- struct{}{}
	select {
	case err := <-late:
		if !errors.Is(err, io.ErrClosedPipe) {
			t.Errorf("late write returned %v", err)
		}
	case <-time.After(5 * time.Second):
		t.Error("late provider could not settle")
	}
}

func TestNativeRRDArchiveClosesOnRejectedChunk(t *testing.T) {
	device := rawArchiveDevice(t)
	provider, request := goodArchive(), rawRequest()
	request.MaxBytes--
	release := make(chan struct{})
	defer close(release)
	written := make(chan error, 1)
	provider.copy = func(_ context.Context, _ profile.RRDOrigin, _ profile.RRDArchiveRequest, out io.Writer) (profile.RRDReceipt, error) {
		_, err := out.Write(rawRRD)
		written <- err
		<-release
		return profile.RRDReceipt{}, err
	}
	reply := make(chan error, 1)
	go func() {
		result, err := device.RRDArchive(context.Background(), rawOrigin, request, provider)
		if len(result.Bytes) != 0 {
			t.Error("over-limit operation returned bytes")
		}
		reply <- err
	}()
	select {
	case err := <-written:
		if !errors.Is(err, io.ErrShortWrite) {
			t.Errorf("rejected chunk returned %v", err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("snapshot chunk was not rejected")
	}
	select {
	case err := <-reply:
		var problem *bigip.Error
		if !errors.As(err, &problem) || problem.Code != "bigip.rrd.archive-size" {
			t.Errorf("rejected snapshot returned %v", err)
		}
	case <-time.After(5 * time.Second):
		t.Error("rejected chunk pinned the native callback")
	}
}
