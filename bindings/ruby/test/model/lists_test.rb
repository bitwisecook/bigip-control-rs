# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Fields that hold a list, and words that the catalogue does not have.

require "minitest/autorun"
require "bigip"

class ListsTest < Minitest::Test
  ARCHIVE = File.expand_path("../../../../fixtures/lists.scf", __dir__)
  Ltm = BigIP::Model::Ltm
  Sys = BigIP::Model::Sys
  Session = Ltm::MessageRoutingDiameterProfileSession

  def setup
    driver = BigIP::ArchiveDriver.new(BigIP::Connection.file(ARCHIVE), format: :scf)
    @device = BigIP::Adaptor.open({ "backup" => driver }).device("backup")
    @view = @device.load(Ltm::ProfileHttp, Ltm::ProfileHttp2, Session, Sys::Sshd)
  end

  def test_an_empty_list_is_not_a_field_that_is_not_set
    { "two-words" => %w[session basket], "one-word" => %w[session], "no-word" => [] }.each do |name, words|
      assert_equal words, @view.fetch(Ltm::ProfileHttp, "/Common/#{name}").encrypt_cookies
    end
  end

  def test_an_item_has_its_type_or_stays_text
    assert_equal [:alpn, "h3"], @view.fetch(Ltm::ProfileHttp2, "/Common/modes").activation_modes
    assert_equal [3, 4], @view.fetch(Session, "/Common/peer").array_acct_application_id
    networks = ["10.0.0.0/8", "192.0.2.5/32"].map { |text| BigIP::Network.parse(text) }
    assert_equal [*networks, "ALL"], @view.fetch(Sys::Sshd, "").allow
  end

  def test_an_edit_takes_the_items
    edit = @device.transaction.edit(Ltm::ProfileHttp2.ref("/Common/modes"))
    edit.activation_modes = [:npn, "h3"]
    assert_raises(ArgumentError) { edit.activation_modes = [:h3] }
    assert_raises(TypeError) { edit.activation_modes = "npn" }
  end
end
