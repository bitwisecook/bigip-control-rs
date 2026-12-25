// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package native

// TenantEffect is what a request to AS3 does with an object. A later version
// can give another word.
type TenantEffect string

// The effects that this version knows.
const (
	TenantCreate TenantEffect = "create"
	TenantUpdate TenantEffect = "change"
	TenantDelete TenantEffect = "delete"
)

// TenantChange is one object that a request makes, changes or deletes. It has
// no value.
type TenantChange struct {
	Effect TenantEffect
	// Kind is the kind, such as ltm/pool, and Path the full path.
	Kind, Path string
	// Properties are the properties that change, with their names in tmsh.
	Properties []string
	// OnlySecrets is true when only secrets differ. AS3 encrypts a secret again
	// for each request, so the secret can be the same one.
	OnlySecrets bool
}

// Key returns the key of the object, which finds it in a [View].
func (change TenantChange) Key() Key { return Key{Kind: change.Kind, Name: change.Path} }

// TenantReview is what a comparison found for one AS3 tenant.
type TenantReview struct {
	Tenant string
	// Version is the version of AS3, such as 3.56.0-10.
	Version string
	// LockKey is the key of the stored declaration. It is empty for a tenant
	// that AS3 does not have.
	LockKey string
	// Changes are what the request does.
	Changes []TenantChange
	// Drift is how the device differs from the last declaration before the
	// request.
	Drift []TenantChange
}

// TemporaryFileState is what happened to a temporary file. A later version can
// give another word.
type TemporaryFileState string

// The states that this version knows.
const (
	TemporaryFileRemoved TemporaryFileState = "removed"
	TemporaryFileLeft    TemporaryFileState = "left"
)

// TemporaryFileReason is why a temporary file stays on the device. A later
// version can give another word.
type TemporaryFileReason string

// The reasons that this version knows.
const (
	FileWasThereBefore TemporaryFileReason = "was-there-before"
	FileOfOtherRequest TemporaryFileReason = "other-request"
	FileWithoutTenant  TemporaryFileReason = "no-tenant-in-name"
	FileInDoubt        TemporaryFileReason = "in-doubt"
	FileWithoutAccess  TemporaryFileReason = "no-access"
	FileRemovalFailed  TemporaryFileReason = "failed"
)

// TemporaryFile is a temporary file that an AS3 deployment made.
type TemporaryFile struct {
	Path  string
	State TemporaryFileState
	// Reason is empty for a file that was removed.
	Reason TemporaryFileReason
}
