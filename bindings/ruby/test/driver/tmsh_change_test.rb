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

SETTINGS = { host: "127.0.0.1", username: "reader", password: "fixture", verify_tls: false,
             port: Integer(ENV.fetch("BIGIP_REST_PORT"), 10) }.freeze

def adaptor_of(driver, client = BigIP::Client.new)
  client.adaptor(driver: driver, authority: "fixture")
end

adaptor = adaptor_of(BigIP::RestDriver.new(**SETTINGS))
writer = adaptor.tmsh_writer(limit: 90)

pool = BigIP::TmshQuery.new("ltm pool", name: BigIP::ObjectPath.new("/Common/web"))
check_pool(adaptor.tmsh(pool))
adaptor.tmsh(BigIP::TmshQuery.new("ltm pool", action: :show, pattern: "/Common/w*", arguments: [:members]))
adaptor.tmsh(BigIP::TmshQuery.new("ltm pool", folder: "/Common", without_defaults: true))
help = adaptor.tmsh(BigIP::TmshQuery.new("ltm pool", action: :help))
same([help.entries, help.text], [nil, "done"])
fails(BigIP::BindingError, "01020036:3") { adaptor.tmsh(BigIP::TmshQuery.new("sys nothing", name: "a")) }
fails(BigIP::BindingError, "more than one object") { adaptor.tmsh(BigIP::TmshQuery.new("ltm pool", name: "all")) }
check_pool(adaptor.tmsh(pool))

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

refused("Answered", "01020036:3") { writer.run(command(:save, "sys config")) }
refused("MaybeDelivered", "not known") { writer.run(command(:run, "util ping")) }
refused("NotSent", "more than one object") { writer.run(command(:delete, "ltm pool", name: "all")) }
refused("NotSent", "no commands") { writer.transaction([], :apply) }
refused("NotSent", "only create, modify and delete") { writer.transaction([command(:reboot)], :apply) }
password = command(:modify, "ltm monitor http", name: "p", arguments: [:password, BigIP::SecretToken.new("probe")])
same(fails(BigIP::SecretError) { writer.run(password) }.reason, :no_resolver)
with_secrets = adaptor_of(BigIP::RestDriver.new(secrets: ->(_) { "sentinel-hunter2" }, **SETTINGS)).tmsh_writer
refused("NotSent", "Use SSH") { with_secrets.run(password) }
fails(TypeError) { command(:reboot, arguments: "slot") }
no_bridge = adaptor_of(BigIP::RestDriver.new(**SETTINGS), BigIP::Client.new(executable: "does-not-exist"))
refused("NotSent", "") { no_bridge.tmsh_writer.run(command(:reboot)) }

# A driver of the user gets the same request. This one is offline after the first change.
offline = false
answers = {
  "/mgmt/tm/sys/version" => { entries: { version: { nestedStats: { entries: {
    Version: { description: "21.1.0.4" }, Build: { description: "0.0.3" }
  } } } } },
  "/mgmt/tm/cm/device" => { items: [{ selfDevice: true, machineId: "lab" }] },
  "/mgmt/tm/util/bash" => { kind: "tm:util:bash:runstate", command: "run",
                            commandResult: "done\n__tcl_lsp_tmsh_status=ok\n" }
}
own = adaptor_of(BigIP::CustomRestDriver.new do |request|
  raise "sentinel-hunter2" if offline && request.method == "POST"

  [200, { "Content-Type" => "application/json" }, JSON.generate(answers.fetch(request.target))]
end)
same(own.tmsh(BigIP::TmshQuery.new("ltm", action: :help)).text, "done")
same(own.tmsh_writer.run(command(:save, "sys config")), "done")
offline = true
lost = refused("MaybeDelivered", "not known") { own.tmsh_writer.run(command(:reboot)) }
same(lost.cause.message, "sentinel-hunter2")
