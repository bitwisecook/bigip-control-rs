# Tcl archive driver

[Tcl adaptor](index.md)

Create a `::bigip::ArchiveDriver` with `::bigip::Connection file path` or
`::bigip::Connection bytes name content`. `-format` is `scf`, `ucs` or `qkview`. Without it, the
driver infers the format. For an encrypted UCS, `-passphrase` is a `::bigip::SecretToken` or the
name of a secret, and the `secrets` provider gives the value.

The driver only reads. Its observations have no revision of a device. A QKView can leave data
out, and then the state of the field is `unread`.

Run `tclsh bindings/tcl/examples/adaptor/archive.tcl scf fixtures/archive-objects.scf`.

<!-- example: source bindings/tcl/examples/adaptor/archive.tcl -->
