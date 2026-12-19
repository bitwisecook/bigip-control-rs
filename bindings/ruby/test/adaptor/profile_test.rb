# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Profiles and providers: an archive, an ordered profile, and values that hide their providers.

require_relative "adaptor_case"

class ProfileTest < AdaptorCase
  def test_an_archive_is_read_only
    archive = File.expand_path("../../../../fixtures/archive-objects.scf", __dir__)
    device = device_of(BigIP::Profile.archive("archive-objects.scf", File.binread(archive)))
    backend = device.key("ltm/pool", "/Tenant/App/backend")
    observed = device.load(keys: [backend]).fetch(backend)
    assert_equal [:present, "archive"], [observed.presence, observed.source]
    tx = device.transaction
    tx.set(backend, ["description"], "changed")
    refused = assert_raises(BigIP::UnsupportedError) { tx.commit }
    assert_equal "bigip.qualify.read-only", refused.code
  end

  def test_an_ordered_profile_reads_and_writes_through_its_first_driver
    lab = fixture
    driver = Driver.new(lab)
    profile = BigIP::Profile.ordered([BigIP::Profile.tmsh(lab), BigIP::Profile.rest(driver)])
    assert_equal :ordered, profile.kind
    device = device_of(profile)
    pool = device.key("ltm/pool", POOL)
    view = device.load(keys: [pool])
    observed = view.fetch(pool)
    # tmsh answers first and gives each field that it reads.
    assert_equal "tmsh", observed.source
    name = observed.fields.keys.first
    refute_nil name
    assert_equal "tmsh", observed.source_of(name)
    assert_empty observed.sources
    assert observed.sources.frozen?
    view.differences.each do |difference|
      assert_kind_of BigIP::SourceDifference, difference
      assert_equal "tmsh", difference.source
      refute_empty difference.others
      assert_equal difference.others, observed.differences.fetch(difference.field) if difference.key == pool
    end

    tx = device.transaction(request_id: "ordered-1")
    tx.set(pool, ratio_path, 5)
    tx.load
    # tmsh carries the whole change, so it is one switch, not groups.
    assert_empty tx.preview.groups
    assert_same tx, tx.accept_ordered
    outcome = tx.commit
    assert outcome.committed?
    assert_equal 5, lab.ratio(POOL, WEB1)
    assert_same outcome, outcome.accept_ordered
  end

  def test_an_ordered_profile_takes_only_rest_and_tmsh
    profile = BigIP::Profile.ordered([BigIP::Profile.fixture(fixture), BigIP::Profile.archive("a.scf", "")])
    refused = assert_raises(BigIP::InvalidError) { BigIP::Adaptor.open({ "east-a" => profile }) }
    assert_equal "bigip.profile.drivers", refused.code
    assert_raises(TypeError) { BigIP::Profile.ordered([BigIP::Profile.fixture(fixture), "rest"]) }
    assert_raises(TypeError) { BigIP::Profile.tmsh("lab") }
  end

  def test_the_values_are_immutable_and_hide_their_providers
    profile = BigIP::Profile.rest(->(_request) { [200, {}, "dummy-one"] })
    assert profile.frozen?
    refute_includes profile.inspect, "Proc"
    providers = BigIP::Providers.in_memory(secrets: ->(_lookup) { "dummy-one" })
    assert providers.secrets?
    refute_includes providers.inspect, "Proc"
    assert_raises(NoMethodError) { BigIP::View.new("east-a", []) }
    assert_raises(ArgumentError) { BigIP::Profile.rest }
    assert_raises(TypeError) { BigIP::Adaptor.open({ "east-a" => "rest" }) }
  end
end
