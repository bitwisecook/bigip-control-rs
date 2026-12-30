// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//go:build cgo

package native

/*
#include "callbacks.h"
*/
import "C"

import bigip "github.com/bitwisecook/bigip-control-rs/bindings/go"

var (
	_ [ExpiryPresenceUnknown]struct{} = [C.BIGIP_CERTIFICATE_PRESENCE_UNKNOWN]struct{}{}
	_ [ExpiryUnread]struct{}          = [C.BIGIP_CERTIFICATE_EXPIRY_UNREAD]struct{}{}
	_ [ExpiryMissing]struct{}         = [C.BIGIP_CERTIFICATE_EXPIRY_MISSING]struct{}{}
	_ [ExpiryInvalid]struct{}         = [C.BIGIP_CERTIFICATE_EXPIRY_INVALID]struct{}{}
	_ [ExpiryOutOfRange]struct{}      = [C.BIGIP_CERTIFICATE_EXPIRY_OUT_OF_RANGE]struct{}{}
	_ [ExpiryUnavailable]struct{}     = [C.BIGIP_CERTIFICATE_EXPIRY_UNAVAILABLE]struct{}{}

	_ [CertificateNoUnreadReason]struct{} = [C.BIGIP_CERTIFICATE_NO_UNREAD_REASON]struct{}{}
	_ [CertificateNotRequested]struct{}   = [C.BIGIP_CERTIFICATE_NOT_REQUESTED]struct{}{}
	_ [CertificateNotVisible]struct{}     = [C.BIGIP_CERTIFICATE_NOT_VISIBLE]struct{}{}
	_ [CertificateTruncated]struct{}      = [C.BIGIP_CERTIFICATE_TRUNCATED]struct{}{}
	_ [CertificateUnsupported]struct{}    = [C.BIGIP_CERTIFICATE_UNSUPPORTED]struct{}{}
	_ [CertificateReadFailed]struct{}     = [C.BIGIP_CERTIFICATE_READ_FAILED]struct{}{}
)

func certificateTimestamp(value C.bigip_certificate_timestamp) *CertificateTimestamp {
	return &CertificateTimestamp{Seconds: int64(value.seconds), Nanoseconds: uint32(value.nanoseconds)}
}

func (view *libraryView) certificateExpiryInventory() (CertificateExpiryInventory, error) {
	ptr, ok := view.h.use()
	if !ok {
		return CertificateExpiryInventory{}, closedError("view")
	}
	defer view.h.done()

	var inventory *C.bigip_certificate_expiry
	var problem *C.bigip_error
	if C.bigip_view_certificate_expiry((*C.bigip_view)(ptr), &inventory, &problem) != C.BIGIP_SUCCEEDED {
		return CertificateExpiryInventory{}, failure(problem)
	}
	defer C.bigip_certificate_expiry_free(inventory)

	report := CertificateExpiryInventory{
		Authority: goText(C.bigip_certificate_expiry_authority(inventory)),
		Complete:  bool(C.bigip_certificate_expiry_complete(inventory)),
		Files:     make([]CertificateFileExpiry, int(C.bigip_certificate_expiry_count(inventory))),
	}
	var readAt C.bigip_certificate_timestamp
	if C.bigip_certificate_expiry_read_at(inventory, &readAt) {
		report.ReadAt = certificateTimestamp(readAt)
	}
	var refusal C.bigip_certificate_expiry_refusal_record
	if C.bigip_certificate_expiry_refusal(inventory, &refusal) {
		report.Refusal = &CertificateInventoryRefusal{
			Class: goText(refusal.class_name), Code: goText(refusal.code), Message: goText(refusal.message),
		}
	}
	for i := range report.Files {
		var row C.bigip_certificate_expiry_row
		if !C.bigip_certificate_expiry_at(inventory, C.size_t(i), &row) || row.key == nil {
			return CertificateExpiryInventory{}, &bigip.Error{
				Class: bigip.ClassInternal, Code: "bigip.go.certificate-expiry-row",
				Message: "the native certificate expiry inventory has an unreadable row",
			}
		}
		file := &report.Files[i]
		file.Key = goKey(row.key)
		if row.state == C.BIGIP_CERTIFICATE_EXPIRES {
			file.ExpiresAt = certificateTimestamp(row.expires)
		} else {
			file.Unavailable = &CertificateExpiryUnavailable{
				State: ExpiryState(row.state), Reason: CertificateUnreadReason(row.unread_reason),
				Detail: goText(row.reason_detail),
			}
		}
	}
	return report, nil
}

var (
	_ [SSLClientside]struct{} = [C.BIGIP_SSL_CLIENTSIDE]struct{}{}
	_ [SSLServerside]struct{} = [C.BIGIP_SSL_SERVERSIDE]struct{}{}
	_ [CipherSuites]struct{}  = [C.BIGIP_SSL_CIPHER_SUITES]struct{}{}
	_ [CipherGroup]struct{}   = [C.BIGIP_SSL_CIPHER_GROUP]struct{}{}
)

func tlsFindingError(message string) error {
	return &bigip.Error{Class: bigip.ClassInternal, Code: "bigip.protocol.internal", Message: message}
}

func (view *libraryView) certificateFindings() (CertificateFindings, error) {
	ptr, ok := view.h.use()
	if !ok {
		return CertificateFindings{}, closedError("view")
	}
	defer view.h.done()

	var report *C.bigip_certificate_findings
	var problem *C.bigip_error
	if C.bigip_view_certificate_findings((*C.bigip_view)(ptr), &report, &problem) != C.BIGIP_SUCCEEDED {
		return CertificateFindings{}, failure(problem)
	}
	defer C.bigip_certificate_findings_free(report)
	result := CertificateFindings{
		Certificates: make([]Certificate, int(C.bigip_certificate_findings_count(report))),
		Unread:       make([]UnreadCertificate, int(C.bigip_certificate_findings_unread_count(report))),
	}
	for i := range result.Certificates {
		var row C.bigip_certificate_finding
		if !C.bigip_certificate_findings_at(report, C.size_t(i), &row) {
			return CertificateFindings{}, tlsFindingError("the native certificate findings have an unreadable row")
		}
		result.Certificates[i] = Certificate{
			Path: goText(row.path), Position: int(row.position), Subject: goText(row.subject),
			Issuer: goText(row.issuer), Expires: *certificateTimestamp(row.expires),
			Key: CertificatePublicKey{
				Algorithm: goText(row.key_algorithm), Bits: uint32(row.key_bits), Curve: goText(row.key_curve),
			},
		}
	}
	for i := range result.Unread {
		var row C.bigip_certificate_unread
		if !C.bigip_certificate_findings_unread_at(report, C.size_t(i), &row) {
			return CertificateFindings{}, tlsFindingError("the native certificate findings have an unreadable diagnostic")
		}
		result.Unread[i] = UnreadCertificate{Path: goText(row.path), Reason: goText(row.reason)}
	}
	return result, nil
}

func (view *libraryView) sslProfileFindings() ([]SSLProfile, error) {
	ptr, ok := view.h.use()
	if !ok {
		return nil, closedError("view")
	}
	defer view.h.done()

	var report *C.bigip_ssl_profile_findings
	var problem *C.bigip_error
	if C.bigip_view_ssl_profile_findings((*C.bigip_view)(ptr), &report, &problem) != C.BIGIP_SUCCEEDED {
		return nil, failure(problem)
	}
	defer C.bigip_ssl_profile_findings_free(report)
	result := make([]SSLProfile, int(C.bigip_ssl_profile_findings_count(report)))
	for i := range result {
		var row C.bigip_ssl_profile_finding
		if !C.bigip_ssl_profile_findings_at(report, C.size_t(i), &row) {
			return nil, tlsFindingError("the native SSL profile findings have an unreadable row")
		}
		profile := SSLProfile{Path: goText(row.path), Side: SSLSide(row.side)}
		if row.ciphers != nil {
			profile.Ciphers = &CipherSelection{
				Kind: CipherSelectionKind(row.cipher_kind), Value: goText(row.ciphers),
			}
		}
		if row.post_quantum_known {
			profile.PostQuantumGroups = make([]string, int(row.post_quantum_count))
			for j := range profile.PostQuantumGroups {
				group := C.bigip_ssl_profile_findings_group(report, C.size_t(i), C.size_t(j))
				if group == nil {
					return nil, tlsFindingError("the native SSL profile findings have an unreadable group")
				}
				profile.PostQuantumGroups[j] = goText(group)
			}
		}
		result[i] = profile
	}
	return result, nil
}
