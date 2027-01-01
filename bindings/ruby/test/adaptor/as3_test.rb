# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "adaptor_case"

class As3Test < AdaptorCase
  FIXTURES = File.expand_path("../../../../fixtures/as3-deployment", __dir__)

  def setup
    super
    # Each line has the method, the path, the status and the body.
    replies = File.readlines("#{FIXTURES}/replies.tsv", chomp: true).to_h do |line|
      method, path, status, body = line.split("\t", 4)
      [[method, path], [Integer(status), { "Content-Type" => "application/json" }, body]]
    end
    @device = device_of(rest_over { |request| replies.fetch([request.method, request.target[/\A[^?]*/]]) })
  end

  def test_a_comparison_shows_the_objects
    declaration = File.read("#{FIXTURES}/declaration.json")
    application = @device.fast_render(File.read("#{FIXTURES}/render.json"))
    assert_equal %w[own/pool Shop A1], [application.template, application.tenant, application.name]
    assert_includes application.declaration, '"web"'
    {
      "deploy@3.56.0-10" => @device.as3_workload(declaration, tenant: "Shop", owner: "payments"),
      "Hash" => @device.as3_workload(JSON.parse(declaration), tenant: "Shop", owner: "payments"),
      "deploy-application@3.56.0-10" => @device.fast_workload(application, owner: "payments")
    }.each do |operation, change|
      assert_empty change.tenant_reviews
      assert_same change, change.compare
      review, *others = change.tenant_reviews
      assert_empty others
      assert_equal ["Shop", "3.56.0-10", nil, []], [review.tenant, review.version, review.lock_key, review.drift]
      made, *others = review.changes
      assert_empty others
      assert_equal [:create, "ltm/pool", "/Shop/A1/web", []], [made.effect, made.kind, made.path, made.properties]
      refute made.only_secrets?
      assert_equal "ltm/pool /Shop/A1/web", @device.key(made.kind, made.path).to_s
      refused = assert_raises(BigIP::Error) { change.qualify }
      assert_equal "bigip.qualify.capability", refused.code
      assert_includes refused.message, operation unless operation == "Hash"
    end
  end

  def test_a_wrong_input_is_refused
    {
      "bigip.c.argument" => -> { @device.as3_workload('{"a": hidden}', tenant: "Shop", owner: "payments") },
      "bigip.preview.path" => -> { @device.as3_retirement("Common", owner: "payments") },
      "bigip.fast.invalid" => -> { @device.fast_render({ "name" => "own" }) }
    }.each do |code, call|
      error = assert_raises(BigIP::Error, &call)
      assert_equal code, error.code
      refute_includes error.message, "hidden"
    end
    assert_raises(BigIP::Error) { @device.fast_retirement("Shop", "a/b", owner: "payments") }
    assert_raises(TypeError) { @device.fast_workload("A1", owner: "payments") }
    assert_equal "retire", @device.as3_retirement("Shop", owner: "payments", request_id: "retire").request_id
  end

  def test_an_unknown_word_stays_a_text
    file = BigIP::TemporaryFile.from_h("path" => "/Common/x", "state" => "left", "reason" => "was-there-before")
    assert_equal %i[left was_there_before], [file.state, file.reason]
    file = BigIP::TemporaryFile.from_h("path" => "/Common/x", "state" => "later", "reason" => nil)
    assert_equal ["later", nil], [file.state, file.reason]
  end
end
