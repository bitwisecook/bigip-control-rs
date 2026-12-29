# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The value of a database variable in its own type.

require "minitest/autorun"
require "bigip"

class VariablesTest < Minitest::Test
  ARCHIVE = File.expand_path("../../../../fixtures/variables/backup.ucs", __dir__)
  Db = BigIP::Model::Sys::Db
  OutsideRange = BigIP::Model::OutsideRange

  def self.load(connection, format)
    driver = BigIP::ArchiveDriver.new(connection, format: format)
    BigIP::Adaptor.open({ "saved" => driver }).device("saved").load(Db)
  end

  def self.view
    @view ||= load(BigIP::Connection.file(ARCHIVE), :ucs)
  end

  def variable(name)
    self.class.view.fetch(Db, name)
  end

  def test_each_value_has_its_own_type
    assert_equal "enable", variable("lab.switch").value
    assert_equal true, variable("lab.switch").typed_value
    assert_equal "green", variable("lab.color").typed_value
    assert_equal OutsideRange.new("17"), variable("lab.count").typed_value
    assert_equal 7, variable("lab.large").typed_value
    assert_equal BigIP::Address.parse("192.0.2.1%2"), variable("lab.address").typed_value
  end

  def test_each_default_has_its_own_type
    assert_equal false, variable("lab.switch").typed_default
    assert_equal "blue", variable("lab.color").typed_default
    assert_equal(-1, variable("lab.count").typed_default)
    assert_equal((2**64) - 1, variable("lab.large").typed_default)
    assert_nil variable("lab.address").typed_default
  end

  def test_the_device_gives_the_range
    color = variable("lab.color").permits
    assert_equal [:words, %w[blue green], "one of blue, green"], [color.type, color.words, color.text]
    assert_predicate color.words, :frozen?
    count = variable("lab.count").permits
    assert_equal [:integer, -1, 16], [count.type, count.min, count.max]
    assert_nil variable("lab.large").permits.max
    assert_equal :address, variable("lab.address").permits.type
  end

  def test_the_value_of_a_secret_is_an_error_without_the_value
    secret = variable("lab.password")
    error = assert_raises(BigIP::Error) { secret.typed_value }
    refute_includes error.full_message, "hunter2"
    assert_equal :text, secret.permits.type
  end

  def test_an_scf_gives_no_range
    text = "#TMSH-VERSION: 21.1.0\n\nsys db lab.switch {\n    value \"enable\"\n}\n"
    saved = self.class.load(BigIP::Connection.bytes("saved.scf", text), :scf).fetch(Db, "lab.switch")
    assert_equal "enable", saved.value
    %i[typed_value typed_default permits].each do |name|
      error = assert_raises(BigIP::UnsupportedError) { saved.public_send(name) }
      assert_equal "bigip.view.not-provided", error.code
    end
  end
end
