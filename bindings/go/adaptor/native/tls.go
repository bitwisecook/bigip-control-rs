// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package native

// CertificateTimestamp holds exact signed Unix seconds and a positive
// fractional offset. It keeps the full range of timestamps from the source.
type CertificateTimestamp struct {
	Seconds     int64
	Nanoseconds uint32
}

// ExpiryState says why a certificate file has no usable expiry time.
type ExpiryState uint32

const (
	ExpiryPresenceUnknown ExpiryState = 2
	ExpiryUnread          ExpiryState = 3
	ExpiryMissing         ExpiryState = 4
	ExpiryInvalid         ExpiryState = 5
	ExpiryOutOfRange      ExpiryState = 6
	ExpiryUnavailable     ExpiryState = 7
)

// CertificateUnreadReason describes why the source supplied no field or
// presence evidence.
type CertificateUnreadReason uint32

const (
	CertificateNoUnreadReason CertificateUnreadReason = 0
	CertificateNotRequested   CertificateUnreadReason = 1
	CertificateNotVisible     CertificateUnreadReason = 2
	CertificateTruncated      CertificateUnreadReason = 3
	CertificateUnsupported    CertificateUnreadReason = 4
	CertificateReadFailed     CertificateUnreadReason = 5
)

// CertificateExpiryUnavailable holds the file-level reason for missing expiry.
type CertificateExpiryUnavailable struct {
	State  ExpiryState
	Reason CertificateUnreadReason
	Detail string
}

// CertificateFileExpiry is one present or unresolved configured file.
// Exactly one of ExpiresAt and Unavailable is set.
type CertificateFileExpiry struct {
	Key         Key
	ExpiresAt   *CertificateTimestamp
	Unavailable *CertificateExpiryUnavailable
}

// CertificateInventoryRefusal is the source diagnostic for a refused
// classification of the certificate file inventory.
type CertificateInventoryRefusal struct {
	Class   string
	Code    string
	Message string
}

// CertificateExpiryInventory contains owned evidence from one loaded view.
// Complete describes coverage across partitions independently of whether a
// file has a readable expiry. An empty complete inventory establishes absence.
type CertificateExpiryInventory struct {
	Authority string
	ReadAt    *CertificateTimestamp
	Complete  bool
	Refusal   *CertificateInventoryRefusal
	Files     []CertificateFileExpiry
}

// CertificateExpiryInventory projects configured certificate file expiry from
// this view without I/O. Load the sys/file/ssl-cert kind to get inventory
// coverage. The result remains usable after the view is closed.
func (view *View) CertificateExpiryInventory() (CertificateExpiryInventory, error) {
	library, err := view.library()
	if err != nil {
		return CertificateExpiryInventory{}, err
	}
	return library.certificateExpiryInventory()
}
