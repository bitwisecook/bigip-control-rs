# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Sends the requests of bindings/tests/test_tmsh_change.py, in their order.

require "bigip"

def same(found, expected)
  raise "expected #{expected.inspect}, found #{found.inspect}" unless found == expected
end

def fails(type, text = "")
  yield
rescue type => error
  raise "unexpected message: #{error.message}" if !error.message.include?(text) || error.message.include?("hunter2")

  error
else
  raise "expected #{type}"
end

def refused(delivery, text, &block)
  error = fails(BigIP::TmshError, text, &block)
  same(error.delivery, delivery)
  error
end

def check_pool(output)
  same(output.warnings, ["ltm/pool is deprecated"])
  same(output.options, ["all-properties"])
  entry = output.entries.first
  same([entry.header, entry.name], ["ltm pool web", "/Common/web"])
  same(entry.settings, [%w[load-balancing-mode round-robin], %w[members none]])
  same(entry["members"], "none")
end

def command(*arguments, **options)
  BigIP::TmshCommand.new(*arguments, **options)
end

PORT = Integer(ENV.fetch("BIGIP_REST_PORT"), 10)
https = BigIP::Connection.https("127.0.0.1:#{PORT}", "reader", verify_tls: false)
driver = BigIP::TmshDriver.new(BigIP::Connection.shell_over_rest(https))
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { "fixture" })
writer = driver.writer(limit: 90, providers: providers)

read = ->(query) { driver.read(query, providers: providers) }
pool = BigIP::TmshQuery.new("ltm pool", name: BigIP::ObjectPath.new("/Common/web"))
check_pool(read.call(pool))
read.call(BigIP::TmshQuery.new("ltm pool", action: :show, pattern: "/Common/w*", arguments: [:members]))
read.call(BigIP::TmshQuery.new("ltm pool", folder: "/Common", without_defaults: true))
help = read.call(BigIP::TmshQuery.new("ltm pool", action: :help))
same([help.entries, help.text], [nil, "done"])
fails(BigIP::BindingError, "01020036:3") { read.call(BigIP::TmshQuery.new("sys nothing", name: "a")) }
fails(BigIP::BindingError, "more than one object") { read.call(BigIP::TmshQuery.new("ltm pool", name: "all")) }
check_pool(read.call(pool))

%i[cp create delete generate install load modify mv publish reset_stats restart revoke run save send_mail start stop
   uninstall].each { |verb| same(writer.run(command(verb, "ltm pool", name: "a")), "done") }
writer.run(command(:reboot))
writer.run(command(:shutdown))
connections = BigIP::TmshQuery.new("sys connection", action: :show)
writer.run(BigIP::TmshCommand.save_to_file(connections, "connections"))
writer.run(command(:delete, "ltm pool", pattern: "/Common/w*"))
members = command(:modify, "ltm pool", name: "/Common/web",
                                       arguments: ["members", "add", ["192.0.2.1:80", ["description", "two words"]]])
writer.run(members)
writer.transaction([members], :validate)
writer.transaction([members], :apply)
stanza = "ltm data-group internal /Common/a {\n    type string\n}\n"
writer.merge(stanza, :apply)
writer.merge(stanza, :validate)
same(writer.edit("ltm pool", "/Common/web", :apply) { |text| text }, false)
same(writer.edit("ltm pool", "/Common/web", :apply) { |text| "#{text}# edited\n" }, true)

refused("answered", "01020036:3") { writer.run(command(:save, "sys config")) }
refused("maybe-delivered", "not known") { writer.run(command(:run, "util ping")) }
refused("not-sent", "more than one object") { writer.run(command(:delete, "ltm pool", name: "all")) }
refused("not-sent", "no commands") { writer.transaction([], :apply) }
refused("not-sent", "only create, modify and delete") { writer.transaction([command(:reboot)], :apply) }
password = command(:modify, "ltm monitor http", name: "p", arguments: [:password, BigIP::SecretToken.new("probe")])
same(fails(BigIP::SecretError) { writer.run(password) }.reason, :no_resolver)
with_secrets = driver.writer(providers: providers.with_secrets { "sentinel-hunter2" })
refused("not-sent", "Use SSH") { with_secrets.run(password) }
fails(TypeError) { command(:reboot, arguments: "slot") }
fails(ArgumentError) { driver.writer(limit: 0) }
sleeping = providers.with_credentials { sleep }
fails(BigIP::WaitTimeoutError) { driver.read(pool, providers: sleeping, timeout: 0.05) }

# A driver of the user gets the same request. This one is offline after the first change.
offline = false
answers = {
  "/mgmt/tm/sys/version" => { entries: { version: { nestedStats: { entries: {
    Version: { description: "21.1.0.4" }, Build: { description: "0.0.3" }
  } } } } },
  "/mgmt/tm/cm/device" => { items: [{ selfDevice: true, machineId: "lab" }] },
  "/mgmt/tm/util/bash" => { kind: "tm:util:bash:runstate", command: "run",
                            commandResult: "done\n__bigip_shell_status=0\n" }
}
exchange = BigIP::Connection.exchange do |request|
  raise "sentinel-hunter2" if offline && request.method == "POST"

  [200, { "Content-Type" => "application/json" }, JSON.generate(answers.fetch(request.target))]
end
own = BigIP::TmshDriver.new(BigIP::Connection.shell_over_rest(exchange))
same(own.read(BigIP::TmshQuery.new("ltm", action: :help)).text, "done")
same(own.writer.run(command(:save, "sys config")), "done")
offline = true
lost = refused("maybe-delivered", "not known") { own.writer.run(command(:reboot)) }
same(lost.cause.message, "sentinel-hunter2")

# A failure without a known delivery is in doubt.
{ nil => "maybe-delivered", {} => "maybe-delivered", { "delivery" => "maybe-delivered" } => "maybe-delivered",
  { "delivery" => "not-sent" } => "not-sent", { "delivery" => "answered" } => "answered" }.each do |record, delivery|
  same(BigIP::TmshError.of(BigIP::BindingError.new("bigip.c.panic", "fault", record)).delivery, delivery)
end
