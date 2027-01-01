# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "minitest/autorun"
require "bigip"

class DocumentsTest < Minitest::Test
  As3 = BigIP::Document::As3
  Do = BigIP::Document::Onboarding
  Ltm = BigIP::Model::Ltm
  FIXTURES = File.expand_path("../../../../fixtures", __dir__)

  def fixture(name)
    File.read(File.join(FIXTURES, "documents", name))
  end

  def as3
    @as3 ||= As3.parse(fixture("as3.json"), As3::Adc)
  end

  def service
    as3.all(As3::ServiceHttps).fetch(0)
  end

  def test_a_service_leads_to_its_certificate_and_key
    refute_includes as3.findings.map(&:level), :error
    entry = service.server_tls.certificates.fetch(0)
    certificate = entry.certificate
    assert_instance_of As3::Certificate, certificate
    assert_equal "fixture certificate", certificate.certificate
    assert_equal "fixture-hush-key", certificate.private_key
    assert_equal ["/shop/web/tls/certificates/0/certificate"], certificate.node.used_by.map(&:path)
    assert_same entry, certificate.node.used_by.fetch(0).object
  end

  def test_a_link_gives_the_object_and_its_place
    web = as3.root.objects.of(As3::Tenant)["shop"].objects.of(As3::Application).fetch("web")
    pool = service.pool
    assert_same pool, web.objects.of(As3::Pool)["pool"]
    assert_same pool, as3.at("/shop/web/pool")
    assert_nil as3.at("/shop/web/none")
    assert_raises(KeyError) { web.objects.fetch("none") }
    word, health = pool.monitors
    assert_equal "http", word
    assert_kind_of As3::Monitor, health
    assert_equal "ok", health.receive
    assert_same web, health.node.parent
    assert_equal ["health", "/shop/web/health"], [health.node.name, health.node.path]
    assert_equal [health], as3.all(As3::Monitor)
  end

  def test_each_value_has_its_type
    first, second = service.virtual_addresses
    assert_equal ["192.0.2.10", 128], [first.address.ip.to_s, second.prefix]
    assert_equal 443, service.virtual_port
    pool = service.pool
    assert_equal :least_connections_member, pool.load_balancing_mode
    assert_equal "least-connections-member", As3::Pool.words(:load_balancing_mode)[:least_connections_member]
    assert_equal Time.utc(2026, 12, 24, 18, 30), as3.root.controls.archive_timestamp
    assert_equal [1, nil], [pool.minimum_members_active, pool.label]
    assert pool.node.given?("loadBalancingMode")
    refute pool.node.given?("minimumMembersActive")
  end

  def test_a_link_to_the_device_finds_its_object_in_a_view
    link = service.profile_http
    assert_equal ["/Common/http", ["ltm/profile/http"]], [link.path, link.kinds]
    connection = BigIP::Connection.file(File.join(FIXTURES, "checkout.scf"))
    device = BigIP::Adaptor.open({ "east-a" => connection }).device("east-a")
    view = device.load(Ltm::Pool)
    pool = view.all(Ltm::Pool).values.fetch(0)
    assert_equal pool, BigIP::Document::DeviceLink.new(pool.name, ["ltm/pool"]).find(view)
    assert_raises(BigIP::NotFoundError) { BigIP::Document::DeviceLink.new("/Common/none", ["ltm/pool"]).find(view) }
    [["ltm/profile/http"], ["ltm/monitor/*"], []].each do |kinds|
      assert_raises(BigIP::NotLoadedError) { BigIP::Document::DeviceLink.new("/Common/none", kinds).find(view) }
    end
  end

  def test_parse_takes_the_class_of_one_block
    monitor = { "class" => "Monitor", "monitorType" => "http" }
    assert_instance_of As3::MonitorHttp, As3.parse(monitor, As3::MonitorHttp).root
    assert_instance_of As3::MonitorHttp, As3.parse(monitor, As3::Monitor).root
    assert_raises(BigIP::InvalidError) { As3.parse(monitor, As3::MonitorTcp) }
    assert_raises(TypeError) { As3.parse(monitor, Do::Vlan) }
  end

  def test_a_block_gives_its_native_object
    whole = Do.parse(fixture("do.json"))
    own = whole.all(Do::SelfIp).fetch(0)
    assert_instance_of BigIP::Model::Net::Self, own.object
    assert_equal "/Common/internal-self", own.object.name
    assert_equal own.vlan.object, own.object.vlan
    assert_equal 4094, own.vlan.object.tag
    assert_equal 2, whole.root.view.all(BigIP::Model::Net::Vlan).size
    block = Do.parse(fixture("do.json"), Do::Device)
    assert_raises(BigIP::Error) { block.all(Do::Vlan).fetch(0).object }
  end

  def test_a_fault_is_an_error_at_the_read
    document = Do.parse(fixture("do-faults.json"))
    assert_equal 2, document.findings.count { |finding| finding.level == :error }
    { "bigip.document.type" => -> { document.at("/Common/wrong-type").tag },
      "bigip.document.no-object" => -> { document.at("/Common/no-value").tag },
      "bigip.document.missing" => -> { document.at("/Common/no-vlan").vlan } }.each do |code, read|
      assert_equal code, assert_raises(BigIP::Error, &read).code
    end
    %w[later-class later-word].each do |name|
      assert_instance_of BigIP::Document::UnknownBlock, document.at("/Common/#{name}")
    end
    assert_equal 5, document.at("/Common/later-class").node.to_h["size"]
  end

  def test_no_text_for_a_person_shows_a_secret
    shown = %w[do.json do-faults.json].flat_map do |name|
      document = Do.parse(fixture(name))
      [document.inspect, *document.findings.flat_map { |one| [one.to_s, one.inspect] },
       *document.all(BigIP::Document::Block).flat_map { |one| [one.inspect, one.node.to_s, one.node.inspect] }]
    end
    refute_includes shown.join("\n"), "hush"
    fault = assert_raises(BigIP::InvalidError) { As3.parse('{"passphrase": "hush') }
    refute_includes fault.message, "hush"
    assert_nil fault.cause
  end

  def test_the_resources_of_the_declarative_api_are_native_objects
    root = BigIP::Document::DeclarativeApi.parse(fixture("declared.json")).root
    server, unknown, pool = root.resources
    assert_instance_of Ltm::Virtual, server.object
    assert_equal pool.object, server.object.default_pool
    assert_equal ["192.0.2.9:80"], pool.object.members.keys
    assert_equal "bigip.declared.kind", assert_raises(BigIP::UnsupportedError) { unknown.object }.code
  end

  def test_each_engine_builds_its_classes
    fast = BigIP::Document::Fast.parse("name" => "mine/other", "parameters" => { "size" => 5 }).root
    assert_equal 5, fast.parameters["size"]
    iapp = BigIP::Document::Iapps.parse("name" => "shop", "template" => "/Common/f5.http").root
    assert_equal ["sys/application/template"], iapp.template.kinds
    input = { "id" => "port", "type" => "NUMBER", "value" => 80 }
    lx = BigIP::Document::IappsLx.parse("name" => "shop", "inputProperties" => [input]).root
    assert_equal 80, lx.input_properties.fetch(0).value
    # A property must not replace a method that each Ruby object needs.
    needed = Object.instance_methods + %i[node]
    %i[As3 DeclarativeApi Onboarding Fast Iapps IappsLx].each do |name|
      engine = BigIP::Document.const_get(name)
      types = engine.constants.map { |constant| engine.const_get(constant) }
      assert_empty types.flat_map { |type| type.instance_methods(false) & needed }
    end
  end
end
