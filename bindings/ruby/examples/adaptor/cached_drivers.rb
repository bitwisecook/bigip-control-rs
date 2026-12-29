# SPDX-License-Identifier: MIT

# Show the pools of a device from a cache, and then from the device.
#
# The program connects to a device over HTTPS and SSH. It only reads, and it changes nothing. Set
# BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS, then run:
#
#   ruby cached_drivers.rb
#
# With BIGIP_TMSH_TRANSPORT=rest, it sends the tmsh commands over iControl REST and does not use SSH.

require "bigip"

Pool = BigIP::Model::Ltm::Pool

# Make one connection for each transport. The environment has the address and the account.
# Always verify the certificate of a real device. Only the local test server has none.
host = ENV.fetch("BIGIP_HOST")
account = ENV.fetch("BIGIP_USERNAME")
https = BigIP::Connection.https(
  "#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", account,
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"),
  ca_file: ENV["BIGIP_CA_FILE"]
)
shell = if ENV["BIGIP_TMSH_TRANSPORT"] == "rest"
          BigIP::Connection.shell_over_rest(https)
        else
          BigIP::Connection.ssh("#{host}:#{ENV.fetch('BIGIP_SSH_PORT', '22')}", account, ENV.fetch("BIGIP_KNOWN_HOSTS"))
        end

# Make one driver for each connection. This step does not connect to the device.
rest = BigIP::RestDriver.new(https)
tmsh = BigIP::TmshDriver.new(shell)

# Put the two drivers in a list. A read uses iControl REST first.
# The tmsh driver gives what iControl REST does not have.
both = BigIP::DriverList.new(rest, tmsh)

# Put a cache in front of the list. It keeps each answer for a maximum of five minutes.
# The result is a driver, so you can also put it in another list.
driver = BigIP::CachedDriver.new(both, max_age: 5 * 60)

# Open the device. The adaptor does not know that the driver has a cache.
# The library asks for the password only when it logs in, and does not keep it.
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
device = BigIP::Adaptor.open({ "site" => driver }, providers: providers).device("site")

# Load the pools two times. The first load reads from the device.
# The second load uses the cache and sends no request.
device.load(Pool)
view = device.load(Pool)

# Show each pool. The types and the links are the same as without a cache.
view.all(Pool).each_value { |pool| puts "#{pool.name}: #{pool.members.size} members" }

# Show the age of the data. The view keeps the time at which the device answered.
puts "the data is #{(Time.now - view.read_at).to_i} seconds old"

# Load the pools from the device again. Use this step when the age of the data is important.
# The cache keeps the new answer. A write always reads from the device, so it does not need this step.
fresh = device.load(Pool, max_age: 0)
puts "the device has #{fresh.all(Pool).size} pools now"

# Show what the cache holds, and how many answers it gave.
device.caches.each { |cache| puts "#{cache.entries} answers kept, #{cache.hits} given" }
