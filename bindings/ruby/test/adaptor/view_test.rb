# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# A load gives a typed View.

require_relative "adaptor_case"

class ViewTest < AdaptorCase
  def test_layered_handle_names_are_the_existing_classes
    names = %i[Device Key View Observation Transaction Preview Prepared Run RunStatus Outcome]
    names.each do |name|
      assert_same BigIP.const_get(name, false), BigIP::Adaptor.const_get(name, false), name
    end
  end

  def test_a_load_gives_a_typed_view
    device = device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(fixture)))
    assert_instance_of BigIP::Adaptor::Device, device
    assert_equal "east-a", device.authority
    pool = device.key("ltm/pool", POOL)
    assert_equal ["ltm/pool", POOL], [pool.kind, pool.name]
    assert_equal pool, device.key("ltm/pool", POOL)
    assert pool.frozen?

    view = device.load(pool)
    assert_instance_of BigIP::Adaptor::View, view
    assert_equal 1, view.size
    assert_kind_of Enumerable, view
    observed = view.observation(pool)
    assert_equal [:present, "rest"], [observed.presence, observed.source]
    assert observed.frozen? && observed.fields.frozen?
    mode = observed.field("load-balancing-mode")
    assert_equal [:known, :text], [mode.state, mode.type]
    assert_kind_of String, mode.value
    assert_equal 2, observed.parts.size
    web1 = observed.parts.values.first
    assert_equal [2, :integer], [web1["ratio"].value, web1["ratio"].type]
    members = observed["members"]
    assert_equal :list, members.type
    assert_equal [WEB1, WEB2], members.value
    assert members.value.frozen?
    assert_equal [pool], view.map(&:ref)
    assert_equal view.first, view[pool]
    assert_instance_of BigIP::Model::Ltm::Pool, view.first
    # The load read only one object, so the view cannot tell if another one exists.
    unread = assert_raises(BigIP::NotLoadedError) { view.fetch(device.key("ltm/pool", "/P/other")) }
    assert_kind_of KeyError, unread

    empty = assert_raises(BigIP::InvalidError) { device.load }
    assert_kind_of ArgumentError, empty
    assert_kind_of BigIP::Error, empty
    assert_equal ["invalid", "bigip.c.argument"], [empty.error_class, empty.code]
    refute empty.retryable?
    assert_raises(BigIP::Error) { device.key("ltm/no-such-kind", "/P/x") }
    assert_raises(TypeError) { device.load(42) }
  end
end
