# SPDX-License-Identifier: MIT

# Checks that an agent can supply the secrets of a plan.

require "bigip"

# Reads a secret that another program, such as Vault Agent, writes to a file.
def mounted_file(lookup)
  path = File.join(lookup.settings.fetch("directory"), lookup.location)
  File.binread(path).delete_suffix("\n") if File.file?(path)
end

map, manifest = ARGV.map { |path| File.read(path, encoding: "UTF-8") }
manifest = JSON.parse(manifest)
client = BigIP::Client.new
agent = BigIP::SecretAgent.new(client.secret_map(map), "file" => method(:mounted_file))

client.estate_secrets(manifest).each do |authority, tokens|
  tokens.each do |token|
    size = agent.get(manifest.fetch("application"), token, &:bytesize)
    puts "#{authority} #{token} #{size} bytes"
  rescue BigIP::SecretError => error
    puts "#{authority} #{token} #{error.reason}"
  end
end
