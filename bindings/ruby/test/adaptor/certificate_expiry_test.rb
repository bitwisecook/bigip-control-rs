# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "adaptor_case"

class CertificateExpiryTest < AdaptorCase
  KIND = "sys/file/ssl-cert"
  ROUTE = "/mgmt/tm/sys/file/ssl-cert"

  def certificate_file(name, **fields)
    { name: name, partition: "Common", fullPath: "/Common/#{name}" }.merge(fields)
  end

  def inventory(status, body)
    reads = 0
    driver = rest_over do |request|
      assert_equal "GET", request.method
      assert_equal ROUTE, request.target.split("?", 2).first
      assert request.body.nil? || request.body.empty?
      reads += 1
      [status, {}, JSON.generate(body)]
    end
    view = device_of(driver).load(KIND, whole: true, partial: true)
    before = reads
    report = view.certificate_expiry_inventory
    assert_operator before, :>, 0
    assert_equal before, reads
    report
  end

  def test_certificate_expiry_keeps_exact_utc_time_and_owned_file_evidence
    report = inventory(200, items: [
      certificate_file("a.crt", expirationDate: -1),
      certificate_file("b.crt", expirationDate: 2**31),
      certificate_file("c.crt", expirationDate: "soon"),
      certificate_file("d.crt"),
    ])
    GC.start
    assert_equal "east-a", report.authority
    assert report.complete?
    assert report.read_at.utc?
    assert_operator report.read_at.to_i, :>, 0
    assert_nil report.refusal
    assert report.frozen? && report.files.frozen?
    first, second, invalid, missing = report.files
    assert_equal "/Common/a.crt", first.key.name
    assert_equal(-1, first.expires_at.to_i)
    assert first.expires_at.utc? && first.expires_at.frozen?
    assert_nil first.unavailable
    assert_equal 2**31, second.expires_at.to_i
    assert_equal 0, second.expires_at.nsec
    assert_nil invalid.expires_at
    assert_equal :invalid, invalid.unavailable.state
    assert_equal :missing, missing.unavailable.state
  end

  def test_empty_and_refused_inventories_are_distinct
    empty = inventory(200, items: [])
    assert empty.complete?
    assert_empty empty.files
    assert_nil empty.refusal

    refused = inventory(403, code: 403, message: "Certificate list refused")
    refute refused.complete?
    assert_empty refused.files
    assert_equal "denied", refused.refusal.error_class
    refute_empty refused.refusal.code
    assert refused.refusal.frozen?
  end

  def test_saved_file_has_unread_expiry
    scf = "sys file ssl-cert /Common/saved.crt {\n    revision 1\n}\n"
    driver = BigIP::ArchiveDriver.new(BigIP::Connection.bytes("fixture.scf", scf))
    report = device_of(driver).load(KIND).certificate_expiry_inventory
    assert_equal 1, report.files.length
    found = report.files.first
    assert_equal "/Common/saved.crt", found.key.name
    assert_nil found.expires_at
    assert_equal :unread, found.unavailable.state
    refute_nil found.unavailable.unread_reason
    assert found.unavailable.frozen?
  end
end
