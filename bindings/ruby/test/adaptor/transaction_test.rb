# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# A transaction: its edits, its preview, its commit and revert, a prepared transaction, and the
# activation of an owner that traffic uses.

require_relative "adaptor_case"

class TransactionTest < AdaptorCase
  def test_as3_drafting_and_comparison_are_separate
    lab = fixture
    adaptor = BigIP::Adaptor.open({ "east-a" => BigIP::RestDriver.new(BigIP::Connection.fixture(lab)) })
    device = adaptor.device("east-a")
    document = '{"class":"ADC","schemaVersion":"3.50.0","Shop":{"class":"Tenant","Web":{"class":"Application","template":"generic"}}}'
    draft = device.as3_workload(document, tenant: "Shop", owner: "payments", request_id: "shop")
    assert_equal "shop", draft.request_id
    refute draft.preview.ready?
    assert_equal "bigip.preview.path", assert_raises(BigIP::InvalidError) {
      device.as3_workload(document, tenant: "Other", owner: "payments")
    }.code
    assert_raises(BigIP::Error) { draft.compare(timeout: 2) }
    assert_nil draft.run
    assert_equal 0, lab.writes
  end

  def test_a_transaction_commits_and_reverts
    lab = fixture
    adaptor = BigIP::Adaptor.open({ "east-a" => BigIP::RestDriver.new(BigIP::Connection.fixture(lab)) })
    device = adaptor.device("east-a")
    pool = device.key("ltm/pool", POOL)
    document = '{"partition":"P","name":"shop","resources":[{"kind":"tm:ltm:pool","properties":{"name":"web"}}]}'
    draft = device.declared_workload(document, owner: "payments", request_id: "shop")
    assert_equal "shop", draft.request_id
    tx = device.transaction(request_id: "change-1")
    assert_equal "change-1", tx.request_id
    assert_same tx, tx.set(pool, ratio_path, 5)
    assert_raises(ArgumentError) { tx.set(pool, ratio_path, nil) }
    assert_raises(TypeError) { tx.set(pool, ratio_path, 1.5) }

    unread = tx.preview
    refute unread.ready?
    assert_empty unread.blockers
    assert_equal ["ltm pool #{POOL}"], unread.requirements

    tx.load
    preview = tx.preview
    assert preview.ready?
    assert_empty preview.requirements
    assert_equal 1, preview.changes.size
    change = preview.changes.first
    assert_equal ["managed_change", "ltm/pool", POOL], [change.classification, change.key.kind, change.key.name]
    assert_equal ratio_path, change.path
    assert_equal [2, "set", 5], [change.before, change.operation, change.value]
    assert_equal 64, preview.digest.size
    assert_empty tx.check

    assert_nil tx.run
    outcome = tx.commit
    assert outcome.committed?
    refute_nil outcome.attempt
    assert_equal [5, 1], [lab.ratio(POOL, WEB1), lab.ratio(POOL, WEB2)]

    run = tx.run
    assert_equal run, outcome.run
    found = adaptor.run(run.id)
    assert_equal ["committed", run.id], [found.status.state, found.status.id]

    reverted = outcome.revert
    assert reverted.committed?
    assert_equal 2, lab.ratio(POOL, WEB1)
  end

  def test_a_named_entry_is_added_or_deleted
    lab = fixture
    device = device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(lab)))
    pool = device.key("ltm/pool", POOL)
    members = "ltm/pool/members"
    web3 = pool.part(members, "/P/web3:8443")
    assert_equal [members, "/P/web3:8443", pool], [web3.kind, web3.name, web3.parent]
    assert_nil pool.parent
    refute_equal web3, device.key("ltm/pool", "/P/other").part(members, web3.name)
    assert_raises(TypeError) { pool.part(members, nil) }

    # The key of a part from a view names the same member.
    web1 = device.load(pool).observation(pool).parts.fetch(WEB1).key
    assert_equal pool.part(members, WEB1), web1
    tx = device.transaction(request_id: "members-1")
    tx.add(web3, { "ratio" => 5 })
    tx.delete(web1)
    tx.load
    preview = tx.preview
    assert preview.ready?
    assert_equal [web3, web1], preview.changes.map(&:key)
    assert tx.commit.committed?
    assert_equal [5, 1], [lab.ratio(POOL, web3.name), lab.ratio(POOL, WEB2)]
    assert_equal [WEB2, web3.name], device.load(pool).observation(pool).parts.keys.sort
  end

  def test_edits_converge_pending_and_a_stored_preview
    lab = fixture
    device = device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(lab)))
    pool = device.key("ltm/pool", POOL)

    later = device.transaction
    later.converge(pool, { "description" => BigIP::Pending.new("the cloud address") })
    later.load
    assert_equal "pending", later.preview.changes.first.classification
    refused = assert_raises(BigIP::Error) { later.qualify }
    assert_equal "bigip.preview.pending", refused.code

    planned = device.transaction(request_id: "plan-1")
    planned.set(pool, ratio_path, 7)
    planned.load
    stored = planned.stored
    assert stored.frozen?
    assert_equal planned.preview.digest, stored.fetch("digest")

    again = device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(lab)))
    restored = again.restore(stored)
    assert restored.commit.committed?
    assert_equal 7, lab.ratio(POOL, WEB1)
    assert_raises(BigIP::Error) { again.restore(JSON.generate(version: 0)) }
    tampered = stored.merge("digest" => "0" * 64)
    assert_raises(BigIP::Error) { again.restore(tampered) }

    managed = device.transaction
    managed.converge(pool, { "description" => "checkout" }, managed: ["description"])
    managed.load
    assert_equal [["description"]], managed.preview.changes.map(&:path)
  end

  def test_a_prepared_transaction_switches_on_commit_or_stops
    lab = fixture
    lab.add_portal("/P/portal")
    device = device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(lab)))
    pool = device.key("ltm/pool", POOL)
    item = device.key("apm/policy/policy-item", "/P/portal_ent")

    tx = device.transaction.set(item, ["caption"], "Begin").set(pool, ratio_path, 7)
    tx.hold_limit = 120
    prepared = tx.prepare
    assert_kind_of BigIP::Prepared, prepared
    assert prepared.frozen?
    assert prepared.preview.ready?
    assert_equal prepared.run, tx.run
    assert_equal "prepared", prepared.run.status.state
    assert_equal [2, 6], [lab.ratio(POOL, WEB1), lab.locks]
    assert prepared.commit.committed?
    assert_equal [7, 0], [lab.ratio(POOL, WEB1), lab.locks]
    # A commit uses the handle up.
    done = assert_raises(BigIP::ConflictError) { prepared.stop }
    assert_equal "bigip.prepare.done", done.code

    # A stop gives up the locks and leaves traffic alone.
    other = device.transaction.set(item, ["caption"], "Again").set(pool, ratio_path, 3)
    assert_equal "stopped", other.prepare.stop.state
    assert_equal [7, 0], [lab.ratio(POOL, WEB1), lab.locks]
    assert_raises(ArgumentError) { other.hold_limit = -1 }
  end

  def test_an_owner_that_traffic_uses_changes_by_copy_or_in_place
    lab = fixture
    lab.add_portal("/P/portal").serve("/P/vs", "/P/portal")
    device = device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(lab)))
    item = device.key("apm/policy/policy-item", "/P/portal_ent")
    profile = device.key("apm/profile/access", "/P/portal")

    tx = device.transaction.set(item, ["caption"], "Begin")
    refused = assert_raises(BigIP::InvalidError) { tx.activation(profile, "maybe") }
    assert_includes refused.message, "maybe"
    tx.activation(profile, "in-place").load
    preview = tx.preview
    assert preview.ready?
    assert_equal 1, preview.in_place.size
    owner = preview.in_place.first
    assert_kind_of BigIP::InPlaceOwner, owner
    assert owner.frozen?
    assert_includes owner.reason, "before the switch"
    assert tx.commit.committed?
    # In place: the virtual server keeps the profile, with no copy.
    assert_equal 2, lab.virtual_profiles("/P/vs")

    assert_nil device.present_copy(profile)

    # An edit of an original can follow its copy.
    assert device.transaction.activation(profile, "copy").set(item, ["caption"], "First").load.commit.committed?
    copy = device.present_copy(profile, timeout: 10)
    assert copy.key.name.start_with?("/P/portal_g")
    refute_empty copy.version
    assert device.transaction.follow_copies.set(item, ["caption"], "Second").load.preview.ready?

    # A kind without a choice of activation is a blocker.
    other = device.transaction.activation(device.key("ltm/pool", POOL), "copy").load
    assert_equal ["bigip.activation.kind"], other.preview.blocker_codes
  end
end
