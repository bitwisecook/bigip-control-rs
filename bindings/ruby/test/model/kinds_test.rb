# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The generated classes of BigIP::Model, over the fixture device. The same cases as
# bindings/python/tests/model/test_kinds.py.

require "minitest/autorun"
require "bigip"

class KindsTest < Minitest::Test
  POOL = "/P/checkout"
  WEB1 = "/P/web1:8443"
  WEB2 = "/P/web2:8443"
  Ltm = BigIP::Model::Ltm
  SIGNATURES = File.expand_path("../../sig/bigip/model", __dir__)

  def opened
    lab = BigIP::FixtureDevice.with_pool(POOL, [[WEB1, 2], [WEB2, 3]])
    [lab, BigIP::Adaptor.open({ "east-a" => BigIP::RestDriver.new(BigIP::Connection.fixture(lab)) }).device("east-a")]
  end

  def loaded
    _, device = opened
    key = device.key("ltm/pool", POOL)
    view = device.load(key)
    [view, key, view.fetch(key)]
  end

  def test_a_class_reads_typed_fields_of_an_observation
    view, _, checkout = loaded
    assert_equal POOL, checkout.name
    assert_equal :round_robin, checkout.load_balancing_mode
    assert_equal "round-robin", checkout.word(:load_balancing_mode)
    assert_equal "round-robin", Ltm::Pool.words(:load_balancing_mode)[:round_robin]
    assert_raises(ArgumentError) { checkout.word(:description) }
    assert_nil checkout.description
    assert_equal [WEB1, WEB2], checkout.members.keys.sort
    member = checkout.members[WEB1]
    assert_kind_of Ltm::PoolMember, member
    assert_equal 2, member.ratio
    assert_equal 3, checkout.members[WEB2].ratio
    assert_equal "/P/web1", member.links.node.name
    assert_equal :not_loaded, member.links.node.reason
    assert_raises(BigIP::NotLoadedError) { member.node }
    assert_equal checkout, member.parent
    assert_equal({ POOL => checkout }, view.all(Ltm::Pool))
    assert checkout.members.frozen?
  end

  def test_a_field_that_the_load_did_not_read_is_an_error_not_nil
    _, _, checkout = loaded
    assert_equal :unread, checkout.field_state("traffic-acceleration-status").state
    raised = assert_raises(BigIP::NotLoadedError) { checkout.traffic_acceleration_status }
    assert_equal "bigip.view.not-loaded", raised.code
    assert_kind_of KeyError, raised
  end

  def test_classes_have_real_methods_and_no_dynamic_attributes
    _, _, checkout = loaded
    assert_raises(NoMethodError) { checkout.load_balancing_mode = "ratio-member" }
    assert_raises(NoMethodError) { checkout.no_such_field }
    assert checkout.frozen?
    [Ltm::Pool, Ltm::PoolEdit, Ltm::PoolMember].each do |type|
      assert_equal BasicObject, type.instance_method(:method_missing).owner, type
    end
    assert Ltm::Pool.public_method_defined?(:load_balancing_mode)
    assert_equal "BigIP::Model::Ltm::Pool", Ltm::Pool.name
  end

  def test_a_class_refuses_an_observation_of_another_kind
    view, key, = loaded
    assert_raises(TypeError) { Ltm::Virtual.new(view, view.observation(key)) }
  end

  def test_a_link_refuses_an_object_of_another_kind
    _, key, checkout = loaded
    _, device = opened
    web = device.key("ltm/virtual", "/P/web")
    tx = device.transaction
    edit = Ltm::VirtualEdit.new(tx, web)
    wrong = assert_raises(TypeError) { edit.default_pool = web }
    assert_equal "default-pool takes ltm/pool, not ltm/virtual", wrong.message
    [checkout, key, POOL].each { |right| edit.default_pool = right }
  end

  def test_endpoints_are_equal_by_their_parts
    [["/Common/10.0.0.1%5:any", "/Common/10.0.0.1%5:0"], ["[2001:db8:0::1]:443", "2001:db8::1.443"]].each do |pair|
      assert_equal 1, BigIP::Endpoint.parse_all(pair).uniq.size, pair
    end
    different = ["10.0.0.1:443", "10.0.0.1%0:443", "10.0.0.1%5:443", "10.0.0.1:80", "10.0.0.1",
                 "10.0.0.2:443", "/Common/10.0.0.1:443", "/Common/App/10.0.0.1:443", "web.example.test:443"]
    assert_equal different.size, BigIP::Endpoint.parse_all(different).to_h { |endpoint| [endpoint, 1] }.size
    refute_equal BigIP::Endpoint.parse("10.0.0.1:443"), "10.0.0.1:443"
  end

  def test_an_edit_class_sets_and_clears_through_the_transaction
    lab, device = opened
    tx = device.transaction
    edit = tx.edit(Ltm::Pool.ref(POOL))
    edit.members[WEB1].ratio = 7
    edit.members["web2:8443"].clear_ratio
    assert_raises(ArgumentError) { edit.description = nil }
    assert_raises(NoMethodError) { edit.descripton = "typo" }
    assert_raises(NoMethodError) { edit.description }
    assert_raises(TypeError) { Ltm::VirtualEdit.new(tx, device.key("ltm/pool", POOL)) }
    assert tx.commit.committed?
    assert_equal 7, lab.ratio(POOL, WEB1)
    assert_equal 1, lab.ratio(POOL, WEB2)
  end

  def test_an_edit_of_a_pool_field_is_in_the_preview
    # The fixture device writes only members, so this checks the preview.
    _, device = opened
    tx = device.transaction
    assert_same tx, tx.edit(Ltm::Pool.ref(POOL)) { |pool| pool.description = "checkout" }
    tx.load
    assert_equal [["description"]], tx.preview.changes.map(&:path)
  end

  def test_a_field_that_the_device_sets_has_no_edit
    assert Ltm::Virtual.method_defined?(:fw_active)
    refute Ltm::VirtualEdit.method_defined?(:fw_active=)
    assert Ltm::PoolEdit.method_defined?(:load_balancing_mode=)
    assert Ltm::PoolEdit.method_defined?(:clear_load_balancing_mode)
    assert_equal %w[ltm/pool ltm/pool], [Ltm::Pool::KIND, Ltm::PoolEdit::KIND]
    assert_equal "manage", Ltm::Pool::ACCESS
  end

  def test_every_generated_module_loads_and_matches_its_signatures
    catalogue = BigIP::Model::Kinds::CATALOGUE
    assert_equal catalogue, JSON.parse(BigIP::AdaptorNative.catalogue_module("ltm")).fetch("digest")
    BigIP::Model::Kinds::MODULES.each_value do |name|
      namespace = BigIP::Model.const_get(name)
      signatures = File.read(Dir[File.join(SIGNATURES, "*.rbs")].find { |file| File.read(file).include?("    module #{name}\n") })
      classes = namespace.constants.map { |constant| namespace.const_get(constant) }
      refute_empty classes, name
      classes.each do |type|
        assert_includes signatures, "class #{type.name.split('::').last} < ::#{type.superclass}\n", type.name
      end
    end
  end

  def test_an_edit_takes_the_words_and_the_objects_of_a_field
    _, device = opened
    edit = device.transaction.edit(Ltm::Pool.ref(POOL))
    edit.service_down_action = :reset
    edit.service_down_action = "reset"
    refused = assert_raises(ArgumentError) { edit.service_down_action = :rest }
    assert_match(/service-down-action takes one of :none, :drop/, refused.message)
    edit.monitor = BigIP::Model::MonitorRule.all(Ltm::MonitorTcp.ref("/Common/tcp"), "/Common/http")
    edit.monitor = [Ltm::MonitorTcp.ref("/Common/tcp")]
    assert_raises(TypeError) { edit.monitor = Ltm::Pool.ref("/Common/web") }
    assert_raises(TypeError) { edit.min_active_members = "2" }
  end

  def test_a_new_object_takes_typed_values
    _, device = opened
    tx = device.transaction
    tx.add(Ltm::Pool.ref("/P/new")) { |pool| pool.description = "new" }
    tx.load
    change = tx.preview.changes.first
    assert_equal ["/P/new", "add"], [change.key.name, change.operation]
  end

  def test_addresses_and_networks
    assert_equal ["10.0.0.1%5", 5], BigIP::Address.parse("10.0.0.1%5").yield_self { |found| [found.to_s, found.route_domain] }
    assert_equal "::", BigIP::Address.parse("any6").to_s
    inside = BigIP::Network.parse("10.1.2.3%1/24")
    assert_equal ["10.1.2.3%1/24", IPAddr.new("10.1.2.0/24")], [inside.to_s, inside.to_ipaddr]
    assert inside.include?("10.1.2.200")
    refute inside.include?("10.1.3.1")
    refute inside.include?("::1")
    assert_equal 0, BigIP::Network.parse("any").prefix
    ["10.0.0.1", "10.0.0.1/32", "10.1.2.3%5/8", "::1%2", "any", "any6%2", "::/0"].each do |text|
      assert_equal text, BigIP::Network.parse(text).to_s
    end
    refute_equal BigIP::Network.parse("10.0.0.1"), BigIP::Network.parse("10.0.0.1/32")
    assert_raises(ArgumentError) { BigIP::Network.parse("10.0.0.0/33") }
    assert_raises(IPAddr::Error) { BigIP::Address.parse("web.example.test") }
  end
end
