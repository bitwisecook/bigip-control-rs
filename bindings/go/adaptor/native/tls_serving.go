// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import (
	"net/netip"
	"runtime/cgo"
	"time"
)

// TLSAttribution is independent member and selector evidence for the live TLS
// socket. Leave either string empty when that fact could not be established.
type TLSAttribution struct {
	Member         string
	SelectorDigest string
}

// TLSServingTrustRevision returns the SHA-256 trust revision to record for
// the approved CA certificates in PEM.
func TLSServingTrustRevision(caPEM []byte) (string, error) {
	if err := checkABI(); err != nil {
		return "", err
	}
	var text *C.char
	var problem *C.bigip_error
	if C.bigip_tls_serving_trust_revision(tlsPEM(caPEM), &text, &problem) != C.BIGIP_SUCCEEDED {
		return "", failure(problem)
	}
	defer C.bigip_text_free(text)
	return goText(text), nil
}

// ObserveTLSServing collects an owned receipt for a reviewed path at an
// enrolled literal endpoint. The callback runs while the verified connection
// remains open and supplies independent member and selector observations.
// The timeout covers the handshake and callback. Use [TLSConnection.Remaining]
// to bound the callback's reads and join socket work before returning.
//
// Callback errors are returned unchanged. Panic or runtime.Goexit in the
// callback becomes a typed SDK error. Trust failures skip the callback.
// Pass the receipt and separately observed configuration to [VerifyTLSRollout].
func ObserveTLSServing(request TLSRollout, path TLSServingPath, endpoint netip.AddrPort,
	caPEM []byte, timeout time.Duration, attribute func(*TLSConnection) (TLSAttribution, error)) (TLSHandshakeProof, error) {
	if attribute == nil {
		return TLSHandshakeProof{}, argumentError("a TLS attribution callback is required")
	}
	if err := validateTLSProbe(endpoint, timeout); err != nil {
		return TLSHandshakeProof{}, err
	}

	var args memory
	defer args.release()
	approval := args.tlsRollout(request)
	selection := args.tlsServingPath(path)
	address := args.text(endpoint.String(), "TLS endpoint")
	if args.err != nil {
		return TLSHandshakeProof{}, args.err
	}
	inspection := tlsInspection{inspect: func(conn *TLSConnection) error {
		attribution, err := attribute(conn)
		if err != nil {
			return err
		}
		return conn.onSocket(func(token C.uint64_t) error {
			var args memory
			defer args.release()
			member := args.optional(attribution.Member, "physical member")
			digest := args.optional(attribution.SelectorDigest, "selector digest")
			if args.err != nil {
				return args.err
			}
			var problem *C.bigip_error
			if C.bigip_tls_serving_set_attribution(token, member, digest, &problem) != C.BIGIP_SUCCEEDED {
				return failure(problem)
			}
			return nil
		})
	}}
	held := cgo.NewHandle(&inspection)
	defer held.Delete()
	var receipt *C.bigip_tls_serving_receipt
	var problem *C.bigip_error
	if C.bigip_go_tls_observe_serving(&approval, &selection, address, tlsPEM(caPEM),
		C.uint64_t(timeout.Milliseconds()), C.uintptr_t(held), &receipt, &problem) != C.BIGIP_SUCCEEDED {
		err := failure(problem)
		if inspection.err != nil {
			return TLSHandshakeProof{}, inspection.err
		}
		return TLSHandshakeProof{}, err
	}
	defer C.bigip_tls_serving_receipt_free(receipt)

	var raw C.bigip_tls_handshake_proof
	// The receipt stores a pointer to this record in raw.leaf during the call.
	leaf := (*C.bigip_tls_rollout_leaf)(args.alloc(C.sizeof_bigip_tls_rollout_leaf))
	if !C.bigip_tls_serving_receipt_get(receipt, &raw, leaf) {
		return TLSHandshakeProof{}, tlsInspectionFault("missing native TLS serving receipt")
	}
	proof := TLSHandshakeProof{
		Generation: goText(raw.generation), ScopeRevision: goText(raw.scope_revision),
		Path: copyTLSServingPath(raw.path), ServingMember: goText(raw.serving_member),
		ObservedAt: uint64(raw.observed_at), FreshHandshake: bool(raw.fresh_handshake),
		SelectorDigest: goText(raw.selector_digest), ChainVerified: bool(raw.chain_verified),
		TrustRevision: goText(raw.trust_revision), VerifiedName: goText(raw.verified_name),
	}
	if raw.leaf != nil {
		proof.Leaf = &TLSLeafIdentity{Serial: goText(raw.leaf.serial), SHA256: goText(raw.leaf.sha256)}
	}
	return proof, nil
}
