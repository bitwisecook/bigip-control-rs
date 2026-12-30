# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Connections, drivers and providers: an archive, a list of drivers, the credentials function, and
# values that hide their providers.

require_relative "adaptor_case"

class DriversTest < AdaptorCase
  ARCHIVE = File.expand_path("../../../../fixtures/archive-objects.scf", __dir__)

  def test_an_archive_is_read_only
    sources = [BigIP::Connection.bytes("archive-objects.scf", File.binread(ARCHIVE)), BigIP::Connection.file(ARCHIVE)]
    sources.each do |source|
      device = device_of(BigIP::ArchiveDriver.new(source))
      backend = device.key("ltm/pool", "/Tenant/App/backend")
      observed = device.load(backend).observation(backend)
      assert_equal [:present, "archive"], [observed.presence, observed.source]
      tx = device.transaction
      tx.set(backend, ["description"], "changed")
      refused = assert_raises(BigIP::UnsupportedError) { tx.commit }
      assert_equal "bigip.qualify.read-only", refused.code
    end
  end

  def test_an_archive_resolves_its_passphrase_only_for_an_encrypted_read
    fixtures = ENV.fetch("BIGIP_ARCHIVE_FIXTURES", File.expand_path("../../../../../bigip-archive-rs/fixtures", __dir__))
    skip "the pinned archive fixture directory is absent" unless File.directory?(fixtures)

    asked = []
    deny = false
    resolver = lambda do |lookup|
      asked << [lookup.location, lookup.version]
      raise "private resolver message" if deny

      File.binread(File.join(fixtures, "sample.passphrase"))
    end
    token = BigIP::SecretToken.new("archive-passphrase", version: "v1")
    plain = BigIP::Connection.file(File.join(fixtures, "sample.ucs"))
    encrypted = BigIP::Connection.file(File.join(fixtures, "sample-encrypted.ucs"))
    bytes = BigIP::Connection.bytes("snapshot", File.binread(File.join(fixtures, "sample-encrypted.ucs")))
    adaptor = BigIP::Adaptor.open(
      { "plain" => BigIP::ArchiveDriver.new(plain, format: :ucs, passphrase: token),
        "file" => BigIP::ArchiveDriver.new(encrypted, format: "ucs", passphrase: token),
        "bytes" => BigIP::ArchiveDriver.new(bytes, passphrase: token),
        "later" => BigIP::ArchiveDriver.new(encrypted, passphrase: token),
        "wrong" => BigIP::ArchiveDriver.new(encrypted, format: :qkview, passphrase: token) },
      providers: BigIP::Providers.in_memory(secrets: resolver)
    )
    load = lambda do |authority|
      device = adaptor.device(authority)
      pool = device.key("ltm/pool", "/Common/web_pool")
      device.load(pool).observation(pool).presence
    end
    assert_equal :present, load.call("plain")
    assert_equal "bigip.archive.format", assert_raises(BigIP::Error) { load.call("wrong") }.code
    assert_empty asked
    %w[file bytes file].each { |authority| assert_equal :present, load.call(authority) }
    assert_equal [["archive-passphrase", "v1"]] * 2, asked
    deny = true
    refused = assert_raises(BigIP::Error) { load.call("later") }
    assert_equal "bigip.archive.decrypt", refused.code
    refute_includes refused.message, "private resolver message"

    unknown = assert_raises(BigIP::InvalidError) { BigIP::ArchiveDriver.new(plain, format: :zip) }
    assert_equal "bigip.archive.format", unknown.code
    assert_raises(TypeError) { BigIP::ArchiveDriver.new(plain, passphrase: "cleartext") }
  end

  def test_a_list_of_drivers_reads_and_writes_through_its_first_driver
    lab = fixture
    exchange = Forward.new(lab)
    drivers = [BigIP::TmshDriver.new(BigIP::Connection.fixture(lab)), rest_over(exchange)]
    device = device_of(drivers)
    pool = device.key("ltm/pool", POOL)
    view = device.load(pool)
    observed = view.observation(pool)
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

  def test_explicit_and_legacy_lists_have_the_same_primary_driver
    lab = fixture
    connection = BigIP::Connection.fixture(lab)
    children = [BigIP::TmshDriver.new(connection), BigIP::RestDriver.new(connection)]
    composed = BigIP::ListDriver.new(children, rule: :ordered)
    [children, composed].each do |driver|
      device = device_of(driver)
      assert_instance_of BigIP::Adaptor::Device, device
      pool = device.key("ltm/pool", POOL)
      assert_equal "tmsh", device.load(pool).observation(pool).source
    end
    children.clear
    assert_equal 2, composed.children.size
    assert_predicate composed.children, :frozen?
    assert_equal 0, lab.commits
  end

  def test_cached_reads_opt_in_without_weakening_qualification
    lab = fixture
    exchange = Forward.new(lab)
    rest = rest_over(exchange)
    tree = BigIP::CachedDriver.new(BigIP::ListDriver.new([rest], rule: :ordered), max_age: 60)
    device = device_of(tree)
    writer = device_of(rest)
    pool = device.key("ltm/pool", POOL)
    writer_pool = writer.key("ltm/pool", POOL)
    ratio = ->(view) { view.observation(pool).parts.fetch(WEB1).field("ratio").value }
    assert_equal 2, ratio.call(device.load_kept(pool, max_age: 60))

    change = writer.transaction(request_id: "outside-change")
    change.set(writer_pool, ratio_path, 3)
    assert_predicate change.commit, :committed?
    assert_equal 2, ratio.call(device.load_kept(pool, max_age: 60))
    assert_equal 3, ratio.call(device.load(pool))

    tx = device.transaction(request_id: "cache-qualification")
    tx.set(pool, ratio_path, 4)
    tx.load
    later = writer.transaction(request_id: "outside-later")
    later.set(writer_pool, ratio_path, 5)
    assert_predicate later.commit, :committed?
    refused = assert_raises(BigIP::StaleError) { tx.qualify }
    assert_equal "bigip.preview.changed", refused.code
    assert_nil tx.run
    assert_equal 5, ratio.call(device.load_kept(pool, max_age: 0))
    assert_equal 2, lab.commits
  end

  def test_composed_drivers_validate_limits_and_do_not_gain_raw_methods
    lab = fixture
    connection = BigIP::Connection.fixture(lab)
    leaf = BigIP::RestDriver.new(connection)
    assert_raises(ArgumentError) { BigIP::ListDriver.new([], rule: :ordered) }
    assert_raises(ArgumentError) { BigIP::ListDriver.new([leaf], rule: :parallel) }
    assert_raises(TypeError) { BigIP::ListDriver.new([BigIP::TmuiDriver.new(BigIP::Connection.https("east.example", "reader"))], rule: :ordered) }
    assert_raises(ArgumentError) { BigIP::CachedDriver.new(leaf, max_age: -1) }
    assert_raises(TypeError) { BigIP::CachedDriver.new(leaf, max_age: Float::INFINITY) }
    assert_raises(ArgumentError) { BigIP::CachedDriver.new(leaf, max_age: 60, max_bytes: -1) }

    tree = BigIP::CachedDriver.new(leaf, max_age: 60)
    refute_respond_to tree, :route
    input = JSON.generate(version: 1, operation: "monitor_policy", input: "/Common/tcp")
    assert_raises(ArgumentError) { BigIP::AdaptorNative.native_invoke(tree.to_native, nil, input, nil) }
    assert_equal 0, lab.writes
  end

  def test_persistence_counts_use_the_protected_driver
    reads = 0
    scope = nil
    incomplete = false
    moving = false
    connection = BigIP::Connection.exchange(verifies_tls: true) do |request|
      assert_equal ["POST", "/mgmt/tm/util/bash"], [request.method, request.target]
      command = JSON.parse(request.body).fetch("utilCmdArgs")
      output =
        if command.include?("show sys version")
          "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n"
        elsif command.include?("list /cm device recursive self-device base-mac")
          mac = moving && reads == 5 ? "02" : "01"
          "cm device /Common/a {\n self-device true\n base-mac 02:00:00:00:00:#{mac}\n}\n"
        else
          assert_includes command, "show ltm persistence persist-records #{scope}"
          reads += 1
          row = reads == 2 ? "opaque fixture row\n" : ""
          "Sys::Persistent Connections\n#{row}Total records returned: #{incomplete ? 1 : (row.empty? ? 0 : 1)}\n"
        end
      [200, { "Content-Type" => "application/json" },
       JSON.generate(kind: "tm:util:bash:runstate", commandResult: output + "\n__bigip_shell_status=0\n")]
    end
    device = device_of(BigIP::TmshDriver.new(BigIP::Connection.shell_over_rest(connection)))
    query_type = BigIP::Adaptor::PersistenceQuery
    client = query_type.new(BigIP::Address.parse("192.0.2.10%0"), by: :client)
    node = query_type.new(BigIP::Address.parse("2001:db8::1"), by: :node)
    member = query_type.new(BigIP::Address.parse("2001:db8::1%12"), by: :pool_member, pool: "/Tenant/App/web", port: 8443)
    [
      [client, "client-addr 192.0.2.10%0", 0],
      [node, "node-addr 2001:db8::1", 1],
      [member, "pool /Tenant/App/web node-addr 2001:db8::1%12 node-port 8443", 0]
    ].each do |query, selector, expected|
      scope = selector
      start = Time.now
      result = device.persistence_count(query, timeout: 5)
      assert_instance_of BigIP::Adaptor::PersistenceCount, result
      assert_equal query.native, result.query.native
      assert_equal ["baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3"],
                   [result.device.member, result.device.version, result.device.build]
      assert_equal expected, result.records
      assert_operator result.read_started_at, :>=, start
      assert_operator result.read_started_at, :<=, Time.now
      assert result.read_started_at.utc?
      assert result.frozen? && result.query.frozen?
    end

    scope = "client-addr 192.0.2.10%0"
    incomplete = true
    failure = assert_raises(BigIP::IntegrityError) { device.persistence_count(client) }
    assert_equal "bigip.persistence.reply", failure.code
    incomplete = false
    moving = true
    failure = assert_raises(BigIP::IntegrityError) { device.persistence_count(client) }
    assert_equal "bigip.device.identity-changed", failure.code
    assert_raises(ArgumentError) { query_type.new(client.address, by: :pool_member, pool: "/Tenant/App/web", port: 0) }
    assert_raises(TypeError) { device.persistence_count({ by: :client, ip: "192.0.2.10" }) }
    assert_equal 5, reads
  end

  def test_statistics_use_the_view_and_the_configured_tmctl_driver
    shell_calls = 0
    connection = BigIP::Connection.exchange do |request|
      body = case request.target
             when "/mgmt/tm/ltm/virtual/~P~service?expandSubcollections=true"
               assert_equal "GET", request.method
               { fullPath: "/P/service", generation: 9 }
             when "/mgmt/tm/auth/user/stat-reader"
               assert_equal "GET", request.method
               { partitionAccess: [{ name: "all-partitions", role: "admin" }] }
             when "/mgmt/tm/util/bash"
               assert_equal "POST", request.method
               shell_calls += 1
               { kind: "tm:util:bash:runstate", commandResult: <<~CSV }
                 name,clientside.pkts_in,clientside.pkts_out
                 /P/service,9007199254740993,bad
                 /P/unseen,1,2
                 __bigip_shell_status=0
               CSV
             else
               flunk "unexpected route #{request.target}"
             end
      [200, { "Content-Type" => "application/json" }, JSON.generate(body)]
    end.with_account("stat-reader")
    rest = BigIP::RestDriver.new(connection)
    tmctl = BigIP::TmctlDriver.new(BigIP::Connection.shell_over_rest(connection))
    adaptor = BigIP::Adaptor.open({ "east-a" => [tmctl, rest], "east-b" => rest })
    device = adaptor.device("east-a")
    kind = "ltm/virtual"
    view = device.load(device.key(kind, "/P/service"))
    assert_raises(TypeError) { device.statistics({}, kind) }
    refused = assert_raises(BigIP::InvalidError) { adaptor.device("east-b").statistics(view, kind) }
    assert_equal "bigip.key.invalid", refused.code
    assert_equal 0, shell_calls

    facet = device.statistics(view, kind, timeout: 10)
    assert_equal "east-a", facet.fetch("authority")
    sample = facet.fetch("samples").fetch(0)
    assert_equal "/P/service", sample.fetch("object").fetch("name")
    assert_equal "tmctl", sample.fetch("source")
    assert_equal 9_007_199_254_740_993, sample.fetch("values").fetch("#{kind}#clientside.pkts-in")
    assert_nil sample.fetch("time_unix_ns")
    assert_nil sample.fetch("epoch")
    assert_equal 1, facet.fetch("unjoined").length
    assert_equal "bad", facet.fetch("refused").fetch(0).fetch("text")
    assert_equal 1, shell_calls
  end

  def test_a_live_list_rejects_an_archive_and_tmui
    archive = BigIP::ArchiveDriver.new(BigIP::Connection.bytes("a.scf", ""))
    refused = assert_raises(BigIP::InvalidError) do
      BigIP::Adaptor.open({ "east-a" => [BigIP::RestDriver.new(BigIP::Connection.fixture(fixture)), archive] })
    end
    assert_equal "bigip.adaptor.drivers", refused.code
    tmui = BigIP::TmuiDriver.new(BigIP::Connection.fixture(fixture))
    assert_raises(TypeError) { BigIP::Adaptor.open({ "east-a" => tmui }) }
    assert_raises(TypeError) { BigIP::Adaptor.open({ "east-a" => [archive, "rest"] }) }
    assert_raises(ArgumentError) { BigIP::Adaptor.open({ "east-a" => [] }) }
    twice = assert_raises(BigIP::InvalidError) { BigIP::Adaptor.open({ "east-a" => archive, "east-a": archive }) }
    assert_equal "bigip.adaptor.duplicate", twice.code
  end

  def test_a_connection_names_its_authority_and_account
    https = BigIP::Connection.https("bigip.example:443", "admin", verify_tls: false)
    assert_equal [:https, "bigip.example:443", "admin"], [https.kind, https.authority, https.account]
    tenant = https.with_account("tenant-op")
    assert_equal ["bigip.example:443", "tenant-op", "admin"], [tenant.authority, tenant.account, https.account]
    shell = BigIP::Connection.shell_over_rest(tenant)
    assert_equal [:shell_over_rest, "bigip.example:443", "tenant-op"], [shell.kind, shell.authority, shell.account]
    asm = BigIP::Connection.asm_shell(shell)
    assert_equal :asm_shell, asm.kind
    ssh = BigIP::Connection.ssh("bigip.example:2222", "admin", "known_hosts")
    assert_equal [:ssh, "bigip.example:2222"], [ssh.kind, ssh.authority]
    assert_nil BigIP::Connection.fixture(fixture).authority

    driver = BigIP::TmshDriver.new(ssh, tmui: BigIP::TmuiDriver.new(https), asm: asm, shell: shell)
    assert_equal [ssh, asm, shell], [driver.connection, driver.asm, driver.shell]
    assert_kind_of BigIP::TmuiDriver, BigIP::RestDriver.new(https, tmui: BigIP::TmuiDriver.new(https)).tmui

    refused = assert_raises(BigIP::InvalidError) { BigIP::Connection.https("bigip example", "admin") }
    assert_equal "bigip.connection.authority", refused.code
    [{ ca_pem: "no certificate" }, { ca_pem: "" }, { ca_file: Pathname("missing.pem") },
     { ca_file: "missing.pem", ca_pem: "no certificate" },
     { ca_pem: "no certificate", verify_tls: false }].each do |options|
      refused = assert_raises(BigIP::InvalidError) { BigIP::Connection.https("bigip.example", "admin", **options) }
      assert_equal "bigip.connection.ca", refused.code
    end
    assert_raises(TypeError) { BigIP::Connection.https(:host, "admin") }
    assert_raises(TypeError) { BigIP::Connection.fixture("lab") }
    assert_raises(TypeError) { BigIP::Connection.exchange(fixture) }
    assert_raises(TypeError) { BigIP::Connection.shell_over_rest("https") }
    assert_raises(TypeError) { BigIP::RestDriver.new(https, tmui: https) }
    assert_raises(TypeError) { BigIP::TmshDriver.new(ssh, asm: "asm") }
    assert_raises(ArgumentError) { BigIP::Connection.exchange }
  end

  def test_the_account_of_a_connection_limits_its_roles
    lab = fixture
    device = device_of(BigIP::RestDriver.new(BigIP::Connection.exchange(Forward.new(lab)).with_account("tenant-op")))
    pool = device.key("ltm/pool", POOL)
    assert_equal 1, device.load(pool).size
  end

  # An HTTPS server on 127.0.0.1 that refuses each login, and keeps each request.
  def refusing_server
    key = OpenSSL::PKey::RSA.new(2048)
    name = OpenSSL::X509::Name.parse("/CN=localhost")
    certificate = OpenSSL::X509::Certificate.new
    certificate.version = 2
    certificate.serial = 1
    certificate.subject = certificate.issuer = name
    certificate.public_key = key.public_key
    certificate.not_before = Time.now - 60
    certificate.not_after = Time.now + 3600
    certificate.sign(key, OpenSSL::Digest.new("SHA256"))
    context = OpenSSL::SSL::SSLContext.new
    context.cert = certificate
    context.key = key
    listener = TCPServer.new("127.0.0.1", 0)
    server = OpenSSL::SSL::SSLServer.new(listener, context)
    requests = Queue.new
    worker = Thread.new do
      loop do
        socket = begin
          server.accept
        rescue OpenSSL::SSL::SSLError, IOError
          next
        end
        head = socket.gets("\r\n\r\n").to_s
        length = head[/^content-length: *(\d+)/i, 1].to_i
        requests << head + socket.read(length).to_s
        socket.write("HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\ncontent-length: 2\r\n" \
                     "connection: close\r\n\r\n{}")
        socket.close
      end
    end
    [listener.addr[1], requests, worker]
  end

  def test_the_credentials_function_gives_the_password_at_each_login
    require "openssl"
    require "socket"
    port, requests, worker = refusing_server
    asked = []
    password = BigIP::SecretValue.new("dummy-one")
    providers = BigIP::Providers.in_memory(credentials: lambda do |authority, account|
      asked << [authority, account]
      account == "admin" ? password : nil
    end)
    assert providers.credentials?
    https = BigIP::Connection.https("127.0.0.1:#{port}", "admin", verify_tls: false)
    device = device_of(BigIP::RestDriver.new(https), providers: providers)
    pool = device.key("ltm/pool", POOL)
    refused = assert_raises(BigIP::UnauthenticatedError) { device.load(pool, timeout: 10) }
    assert_equal "bigip.rest.401", refused.code
    assert_equal [["127.0.0.1:#{port}", "admin"]], asked
    login = requests.pop
    assert_includes login, "POST /mgmt/shared/authn/login"
    assert_includes login, "dummy-one"

    tenant = device_of(BigIP::RestDriver.new(https.with_account("tenant-op")), providers: providers)
    failed = assert_raises(BigIP::UnauthenticatedError) { tenant.load(pool, timeout: 10) }
    assert_equal "bigip.credentials.failed", failed.code
    assert_nil failed.cause
    assert_equal ["127.0.0.1:#{port}", "tenant-op"], asked.last

    assert_raises(TypeError) { providers.with_credentials("password") }
    assert_raises(ArgumentError) { providers.with_credentials }
    assert providers.with_credentials { |_authority, _account| "dummy-one" }.credentials?
  ensure
    worker&.kill
  end

  def test_the_values_are_immutable_and_hide_their_providers
    connection = BigIP::Connection.exchange(->(_request) { [200, {}, "dummy-one"] })
    driver = BigIP::RestDriver.new(connection)
    assert connection.frozen?
    assert driver.frozen?
    refute_includes connection.inspect, "Proc"
    refute_includes driver.inspect, "Proc"
    refute_includes BigIP::Connection.bytes("a.scf", "dummy-one").inspect, "dummy-one"
    providers = BigIP::Providers.in_memory(secrets: ->(_lookup) { "dummy-one" },
                                           credentials: ->(_authority, _account) { "dummy-two" })
    assert providers.secrets?
    refute_includes providers.inspect, "Proc"
    assert_raises(NoMethodError) { BigIP::View.new("east-a", []) }
    assert_raises(NoMethodError) { BigIP::Connection.new(:https, [], nil, nil) }
    assert_raises(TypeError) { BigIP::Adaptor.open({ "east-a" => "rest" }) }
    assert_raises(TypeError) { BigIP::Adaptor.open({ "east-a" => connection }) }
  end

  def test_an_exchange_is_a_block_an_object_or_a_subclass
    lab = fixture
    block = BigIP::Exchange.new { |request| lab.answer(request) }
    assert_equal false, block.verifies_tls?
    object = BigIP::Exchange.new(Forward.new(lab), verifies_tls: true)
    assert object.verifies_tls?
    [block, object, Forward.new(lab)].each do |exchange|
      device = device_of(BigIP::RestDriver.new(BigIP::Connection.exchange(exchange)))
      pool = device.key("ltm/pool", POOL)
      assert_equal 1, device.load(pool).size
    end
    assert_raises(ArgumentError) { BigIP::Exchange.new }
    assert_raises(ArgumentError) { BigIP::Exchange.new(Forward.new(lab)) { nil } }
    assert_raises(ArgumentError) { BigIP::Connection.exchange(block) { nil } }
  end
end
