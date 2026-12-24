# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The generated classes of BigIP::Model, over the fixture device. The same cases as
# bindings/python/tests/model/test_kinds.py.

require "minitest/autorun"
require "bigip"
require "bigip/model/ltm"

class KindsTest < Minitest::Test
  POOL = "/P/checkout"
  WEB1 = "/P/web1:8443"
  WEB2 = "/P/web2:8443"
  Ltm = BigIP::Model::Ltm
  MODEL = File.expand_path("../../lib/bigip/model", __dir__)
  SIGNATURES = File.expand_path("../../sig/bigip/model", __dir__)

  def opened
    lab = BigIP::FixtureDevice.with_pool(POOL, [[WEB1, 2], [WEB2, 3]])
    [lab, BigIP::Adaptor.open({ "east-a" => BigIP::RestDriver.new(BigIP::Connection.fixture(lab)) }).device("east-a")]
  end

  def loaded
    _, device = opened
    key = device.key("ltm/pool", POOL)
    view = device.load(keys: [key])
    [view, key, Ltm::Pool.new(view.get(key))]
  end

  def test_a_class_reads_typed_fields_of_an_observation
    view, _, checkout = loaded
    assert_equal POOL, checkout.name
    assert_equal "round-robin", checkout.load_balancing_mode
    assert_nil checkout.description
    assert_equal [WEB1, WEB2], checkout.members.keys.sort
    member = checkout.members[WEB1]
    assert_kind_of Ltm::PoolMembers, member
    assert_equal 2, member.ratio
    assert_equal 3, checkout.members[WEB2].ratio
    assert_equal "/P/web1", member.node
    assert_equal({ POOL => checkout }, Ltm::Pool.all_in(view))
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
    [Ltm::Pool, Ltm::PoolEdit, Ltm::PoolMembers].each do |type|
      assert_equal BasicObject, type.instance_method(:method_missing).owner, type
    end
    assert Ltm::Pool.public_method_defined?(:load_balancing_mode)
    assert_equal "BigIP::Model::Ltm::Pool", Ltm::Pool.name
  end

  def test_a_class_refuses_an_observation_of_another_kind
    view, key, = loaded
    assert_raises(TypeError) { Ltm::Virtual.new(view.get(key)) }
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
    edit = Ltm::PoolEdit.new(tx, Ltm::Pool.key_of(device, POOL))
    edit.members[WEB1].ratio = 7
    edit.members[WEB2].clear_ratio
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
    Ltm::PoolEdit.new(tx, device.key("ltm/pool", POOL)).description = "checkout"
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
    BigIP::Model::Kinds::MODULES.each do |module_name, file|
      require "bigip/model/#{file}"
      signatures = File.read(File.join(SIGNATURES, "#{file}.rbs"))
      namespace = BigIP::Model.const_get(File.read(File.join(MODEL, "#{file}.rb"))[/^    module (\w+)$/, 1])
      classes = namespace.constants.map { |name| namespace.const_get(name) }
      refute_empty classes, module_name
      classes.each do |type|
        base = type < BigIP::Model::KindEdit ? "KindEdit" : "KindObject"
        assert_includes signatures, "class #{type.name.split('::').last} < ::BigIP::Model::#{base}\n", type.name
      end
    end
  end
end
