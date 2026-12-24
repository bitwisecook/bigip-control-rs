# SPDX-License-Identifier: MIT

# Make sure that an agent can supply each secret of a plan before you run the plan.
#
# The program does not connect to a device, and it never shows a secret. The map tells where each
# secret is. The manifest has the plan.
#
#   ruby secrets.rb agent.toml manifest.json

require "bigip"

# This source reads a secret that another program, such as Vault Agent, writes to a file.
def mounted_file(lookup)
  path = File.join(lookup.settings.fetch("directory"), lookup.location)
  File.binread(path).delete_suffix("\n") if File.file?(path)
end

# The agent uses the map to find the source of a secret, and refuses an application that is not in it.
map, manifest = ARGV.map { |path| File.read(path, encoding: "UTF-8") }
manifest = JSON.parse(manifest)
agent = BigIP::SecretAgent.new(BigIP::SecretMap.parse(map), "file" => method(:mounted_file))

# Get each secret of the plan. Show only its size.
BigIP::EstateFixture.secrets(manifest).each do |authority, tokens|
  tokens.each do |token|
    size = agent.get(manifest.fetch("application"), token, &:bytesize)
    puts "#{authority} #{token} #{size} bytes"
  rescue BigIP::SecretError => error
    # The reason tells why there is no value, for example an application without permission.
    puts "#{authority} #{token} #{error.reason}"
  end
end
