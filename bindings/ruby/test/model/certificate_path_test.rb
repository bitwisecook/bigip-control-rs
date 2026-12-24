# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# From a virtual server through its client SSL profile to its certificate and key.

require "minitest/autorun"
require "bigip"

class CertificatePathTest < Minitest::Test
  ARCHIVE = File.expand_path("../../../../fixtures/tls-path/backup.ucs", __dir__)
  FOLLOW = %w[profiles.cert_key_chain.cert profiles.cert_key_chain.key].freeze
  Ltm = BigIP::Model::Ltm
  Sys = BigIP::Model::Sys

  def self.view
    @view ||= device.load(Ltm::Virtual, follow: FOLLOW)
  end

  def self.device
    driver = BigIP::ArchiveDriver.new(BigIP::Connection.file(ARCHIVE), format: :ucs)
    BigIP::Adaptor.open({ "backup" => driver }).device("backup")
  end

  def server(name)
    self.class.view.fetch(Ltm::Virtual, name)
  end

  def pair(name)
    entry = server(name).profiles.of(Ltm::ProfileClientSsl).first.cert_key_chain.values.first
    [entry.cert, entry.key]
  end

  def test_a_program_goes_from_a_virtual_server_to_its_certificate_and_key
    certificate, key = pair("/Shop/checkout")
    assert_instance_of Sys::FileSslCert, certificate
    assert_instance_of Sys::FileSslKey, key
    assert_equal "4A0FC301", certificate.serial_number
    assert_equal true, certificate.matches?(key)
    assert_operator certificate.not_before, :<, certificate.not_after
    assert_operator certificate.not_after, :>, Time.utc(2020)
  end

  def test_a_key_of_another_certificate_does_not_match
    certificate, key = pair("/Shop/mismatch")
    assert_equal false, certificate.matches?(key)
    assert_raises(TypeError) { certificate.matches?(certificate) }
  end

  def test_a_key_with_a_passphrase_is_an_error_and_not_a_no
    certificate, key = pair("/Shop/locked")
    raised = assert_raises(BigIP::UnsupportedError) { certificate.matches?(key) }
    assert_equal "bigip.view.not-readable", raised.code
  end

  def test_the_certificate_names_its_users
    certificate, = pair("/Shop/checkout")
    profiles = certificate.used_by.map(&:owner)
    assert_equal [Ltm::ProfileClientSsl], profiles.map(&:class).uniq
    servers = profiles.flat_map { |profile| profile.used_by.map(&:owner) }
    assert_equal ["/Shop/checkout", "/Shop/locked"], servers.map(&:name).uniq.sort
    assert_includes servers, server("/Shop/checkout")
  end

  def test_each_link_has_its_own_state
    # The archive names the TCP profile and leaves it out, because BIG-IP supplies it.
    checkout = server("/Shop/checkout")
    tcp = checkout.links.profiles.fetch("/Common/tcp").links.profile
    assert_equal [:not_loaded, false], [tcp.reason, tcp.found?]
    assert_raises(BigIP::NotLoadedError) { tcp.object }
    ours = checkout.links.profiles.fetch("/Shop/shop-tls")
    assert_nil ours.links.profile.reason
    assert_equal :clientside, ours.context
    assert_raises(BigIP::NotLoadedError) { checkout.profiles.to_a }
    assert_includes checkout.profiles.names, "/Common/tcp"
  end

  def test_a_view_tells_an_absent_object_from_an_unread_one
    view = self.class.view
    assert_nil view[Ltm::Virtual, "/Shop/nothing"]
    raised = assert_raises(BigIP::NotFoundError) { view.fetch(Ltm::Virtual, "/Shop/nothing") }
    assert_equal "backup has no ltm/virtual /Shop/nothing", raised.message
    assert_equal :none, view.fetch(Ltm::Virtual, "/Shop/nothing") { :none }
    assert_raises(BigIP::Error) { view.all(Ltm::VirtualProfile) }
    assert_equal view.all(Ltm::Virtual).size, view.grep(Ltm::Virtual).size
  end
end
