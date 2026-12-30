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
