# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
# Fields that hold nested blocks.

require "minitest/autorun"
require "bigip"

class BlocksTest < Minitest::Test
  ARCHIVE = File.expand_path("../../../../fixtures/blocks.scf", __dir__)
  Apm = BigIP::Model::Apm
  Ltm = BigIP::Model::Ltm
  Net = BigIP::Model::Net

  def setup
    driver = BigIP::ArchiveDriver.new(BigIP::Connection.file(ARCHIVE), format: :scf)
    device = BigIP::Adaptor.open({ "backup" => driver }).device("backup")
    @view = device.load(Ltm::ProfileHttp, Net::DnsResolver, Net::TunnelsTunnel, Apm::PolicyPolicyItem)
  end

  def test_one_block_has_typed_fields_and_links
    # The file leaves out the block, so each of its fields is unknown.
    plain = @view.fetch(Ltm::ProfileHttp, "/Common/plain").explicit_proxy
    assert_equal "bigip.view.not-provided", assert_raises(BigIP::Error) { plain.enabled? }.code
    profile = @view.fetch(Ltm::ProfileHttp, "/Common/proxy")
    proxy = profile.explicit_proxy
    assert_instance_of Ltm::ProfileHttpExplicitProxy, proxy
    assert_equal true, proxy.enabled?
    assert_equal %w[proxy.example.com proxy.example.net], proxy.host_names
    assert_equal profile, proxy.parent
    use, = proxy.tunnel_name.used_by.to_a
    assert_equal ["explicit-proxy.tunnel-name", profile], [use.field, use.owner]
  end

  def test_blocks_with_names_are_a_hash_at_each_depth
    zones = @view.fetch(Net::DnsResolver, "/Common/names").forward_zones
    assert_equal %w[example.com example.net], zones.keys
    assert_equal %w[192.0.2.53:53 192.0.2.54:53], zones.fetch("example.com").nameservers.keys
  end

  def test_blocks_without_names_keep_their_order
    rules = @view.fetch(Apm::PolicyPolicyItem, "/Common/start").rules
    assert_equal %w[Successful fallback], rules.map(&:caption)
    assert_equal %w[/Common/allow /Common/deny], rules.map { |rule| rule.next_item.name }
  end
end
