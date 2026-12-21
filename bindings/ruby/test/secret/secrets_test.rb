# SPDX-License-Identifier: MIT

require "bigip"
require "tempfile"
require "yaml"

VALUE = "sentinel-hunter2"
FIXTURES = File.expand_path("../../../../fixtures", __dir__)
EXPECTED = JSON.parse(File.read("#{FIXTURES}/secrets/expected.json"))
MAP = <<~TOML
  [sources.vault-prod]
  kind = "vault"
  address = "https://vault.shop.example:8200"
  allow = [{ application = "checkout", locations = ["kv/shop/*"] }]

  [secrets.checkout-probe]
  source = "vault-prod"
  secret = "kv/shop/probe#password"
  version = "3"
TOML

def refused(kind)
  yield
  raise "expected #{kind}"
rescue kind => error
  raise "the error has the value" if error.message.include?("sentinel")

  error
end

def reason
  refused(BigIP::SecretError) { yield }.reason
end

def same(found, expected)
  raise "expected #{expected.inspect}" unless found == expected
end

def resolved(resolver, token = BigIP::SecretToken.new("checkout-probe"))
  value = BigIP.const_get(:SecretRequest).resolve(resolver, token)
  value.reveal
ensure
  value&.clear
end

client = BigIP::Client.new
probe = BigIP::SecretToken.new("checkout-probe")
token = BigIP::SecretToken.new("kv/shop/probe", source: "vault-prod", version: "12")
raise "wrong text" unless token.to_s == "kv/shop/probe in vault-prod version 12"
raise "wrong JSON" unless JSON.parse(JSON.generate([token])) ==
                          [{ "source" => "vault-prod", "secret" => "kv/shop/probe", "version" => "12" }]
raise "wrong key" unless { token => 1 }[BigIP::SecretToken.from_projection(JSON.parse(token.to_json))] == 1

map = client.secret_map(MAP)
raise "wrong map" unless map.sources == { "vault-prod" => "vault" } && map.names == ["checkout-probe"]
raise "wrong copy" unless client.secret_map(map.to_h).to_h == map.to_h

lookup = map.lookup("checkout", probe)
raise "wrong lookup" unless [lookup.kind, lookup.location, lookup.version] == ["vault", "kv/shop/probe#password", "3"]
raise "wrong settings" unless lookup.settings == { "address" => "https://vault.shop.example:8200" }
same(reason { map.lookup("bank", probe) }, :not_allowed)

refused(TypeError) { map.lookup("checkout", "checkout-probe") }
["#{MAP}password = '#{VALUE}'", "token = #{VALUE}"].each { |text| refused(BigIP::BindingError) { client.secret_map(text) } }

agent = BigIP::SecretAgent.new(map, "vault" => ->(_) { VALUE })
agent.check("checkout", probe)
kept = nil
result = agent.get("checkout", probe) do |value|
  kept = value
  raise "wrong value" unless value.reveal == VALUE
  raise "the value is visible" if "#{value} #{value.inspect} #{[value]}".include?(VALUE)

  [JSON.method(:generate), Marshal.method(:dump), YAML.method(:dump)].each do |save|
    refused(TypeError) { save.call([value]) }
  end
  :done
end
raise "wrong result" unless result == :done && kept.reveal == ""

{
  resolver_failed: [->(_) { raise IOError, VALUE }, ->(_) { 5 }],
  not_found: [->(_) {}],
  invalid_value: [->(_) { "" }, ->(_) { "$M$#{VALUE}" }, ->(_) { "\xFF" }]
}.each do |expected, resolvers|
  resolvers.each do |resolver|
    error = refused(BigIP::SecretError) { BigIP::SecretAgent.new(map, vault: resolver).check("checkout", probe) }
    same(error.reason, expected)
    raise "expected a cause" if expected == :resolver_failed && error.cause.nil?
  end
end
same(reason { BigIP::SecretAgent.new(map, {}).check("checkout", probe) }, :no_resolver)

def lookup(location, version: nil)
  BigIP::SecretLookup.new(location, version: version)
end

# The files and the arguments have the same cases in each language.
env_file = BigIP::DotEnvSecretResolver.new("#{FIXTURES}/secrets/example.env")
pairs = BigIP::KeyValueSecretResolver.new("#{FIXTURES}/secrets/example.properties")
arguments = BigIP::ArgumentSecretResolver.new(EXPECTED["arguments"]["given"])
ARGV.unshift(*EXPECTED["arguments"]["given"])
{
  env_file => EXPECTED["example.env"], pairs => EXPECTED["example.properties"],
  arguments => EXPECTED["arguments"]["expected"], BigIP::ArgumentSecretResolver.new => EXPECTED["arguments"]["expected"]
}.each do |resolver, values|
  values.each { |location, value| same([location, resolver.resolve(lookup(location))], [location, value]) }
  raise "a resolver shows a value" if resolver.inspect.include?("sentinel")

  refused(ArgumentError) { resolver.resolve(lookup("plain", version: "2")) }
end
ARGV.shift(EXPECTED["arguments"]["given"].size)
prefixed = BigIP::DotEnvSecretResolver.new("#{FIXTURES}/secrets/example.env", prefix: "KV_")
same(prefixed.resolve(lookup("shop-api-key")), "sentinel-path")
EXPECTED["failures"].each do |name, place|
  kind = name.end_with?(".env") ? BigIP::DotEnvSecretResolver : BigIP::KeyValueSecretResolver
  error = refused(ArgumentError) { kind.new("#{FIXTURES}/secrets/#{name}").resolve(lookup("good")) }
  raise "wrong place #{error.message}" unless error.message.start_with?(place)
end
EXPECTED["arguments"]["refused"].each do |given|
  refused(ArgumentError) { BigIP::ArgumentSecretResolver.new(given) }
end

chain = BigIP::ChainSecretResolver.new(pairs, ->(_) { "last" })
same(%w[equals absent].map { |location| chain.resolve(lookup(location)) }, ["sentinel=one=two", "last"])
broken = BigIP::KeyValueSecretResolver.new("#{FIXTURES}/secrets/no-name.properties")
same(reason { resolved(BigIP::ChainSecretResolver.new(broken, ->(_) { "last" })) }, :resolver_failed)
EXPECTED["environment"].each do |location, variable|
  ENV[variable] = VALUE
  ENV["BIGIP_#{variable}"] = "prefixed"
  token = BigIP::SecretToken.new(location)
  same(resolved(BigIP::EnvSecretResolver.new, token), VALUE)
  same(resolved(BigIP::EnvSecretResolver.new(prefix: "BIGIP_"), token), "prefixed")
ensure
  ENV.delete(variable)
  ENV.delete("BIGIP_#{variable}")
end
held = BigIP::SecretValue.new(VALUE)
same(resolved(->(_) { held }), VALUE)
same(held.bytesize, 0)
shop = BigIP::SecretAgent.new(map, vault: ->(found) { "#{found.location} #{found.version}" })
same(resolved(shop.for_application("checkout")), "kv/shop/probe#password 3")
same(reason { resolved(shop.for_application("bank")) }, :not_allowed)
same(reason { resolved(nil) }, :no_resolver)
same(reason { resolved(->(_) {}) }, :not_found)
driver = BigIP::IControlRest.new(host: "test.invalid", username: "writer", password: "fixture", secrets: arguments)
unsafe = client.adaptor(driver: driver, authority: "east")

# Marshal and YAML cannot write a holder of a credential.
holders = [
  driver, driver.tmsh, unsafe, client.archive("backup.ucs", format: :ucs, passphrase: VALUE),
  BigIP::SshDriver.new(host: "test.invalid", username: "writer", password: VALUE, known_hosts: "hosts")
]
holders.each do |holder|
  refused(TypeError) { Marshal.dump(holder) }
  refused(TypeError) { YAML.dump(holder) }
  raise "#{holder.class} shows a credential" if holder.inspect.include?(VALUE)
end

# A rehearsal asks the map of each agent.
document = JSON.parse(File.read(ARGV.fetch(0)))
virtual = document["manifest"]["objects"].find { |object| object["id"]["kind"] == "ltm/virtual" }
virtual["desired"]["password"] = { secret: "other" }
Tempfile.create("estate") do |file|
  file.write(JSON.generate(document))
  file.flush
  raise "expected no check" unless client.estate_fixture(file.path).check.ready?

  fixture = client.estate_fixture(file.path, agents: { "east" => map })
  raise "wrong secrets" unless fixture.secrets == { "east" => [BigIP::SecretToken.new("other")] }

  blocker = fixture.check.blockers.first
  raise "expected a blocker" unless blocker&.reason&.include?("the secret map has no secret other")
end

puts "Ruby gives a secret only to the driver, and keeps it out of text, JSON and errors"
