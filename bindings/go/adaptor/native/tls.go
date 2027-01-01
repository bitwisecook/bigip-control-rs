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

// CertificatePublicKey describes the algorithm, size and optional curve.
type CertificatePublicKey struct {
	Algorithm string
	Bits      uint32
	Curve     string
}

// Certificate is a readable certificate at a one-based position in a file.
type Certificate struct {
	Path     string
	Position int
	Subject  string
	Issuer   string
	Expires  CertificateTimestamp
	Key      CertificatePublicKey
}

// UnreadCertificate names a present file without per-certificate facts.
type UnreadCertificate struct {
	Path   string
	Reason string
}

// CertificateFindings contains owned per-certificate facts and unread files.
// Coverage belongs to the source view. tmsh can give only the first entry
// of a bundle.
type CertificateFindings struct {
	Certificates []Certificate
	Unread       []UnreadCertificate
}

// CertificateFindings projects the readable details without I/O.
func (view *View) CertificateFindings() (CertificateFindings, error) {
	library, err := view.library()
	if err != nil {
		return CertificateFindings{}, err
	}
	return library.certificateFindings()
}

// SSLSide describes the BIG-IP side of a configured SSL profile.
type SSLSide uint32

const (
	SSLClientside SSLSide = 1
	SSLServerside SSLSide = 2
)

// CipherSelectionKind describes a cipher string or a named cipher group.
type CipherSelectionKind uint32

const (
	CipherSuites CipherSelectionKind = 1
	CipherGroup  CipherSelectionKind = 2
)

// CipherSelection holds the effective cipher string or qualified group path.
type CipherSelection struct {
	Kind  CipherSelectionKind
	Value string
}

// SSLProfile holds the effective settings the supplied view could resolve.
// A nil PostQuantumGroups is unknown. A non-nil empty slice means none.
type SSLProfile struct {
	Path              string
	Side              SSLSide
	Ciphers           *CipherSelection
	PostQuantumGroups []string
}

// SSLProfileFindings projects effective SSL profile facts without I/O.
func (view *View) SSLProfileFindings() ([]SSLProfile, error) {
	library, err := view.library()
	if err != nil {
		return nil, err
	}
	return library.sslProfileFindings()
}
