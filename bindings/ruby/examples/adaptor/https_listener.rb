# SPDX-License-Identifier: MIT

# Create an HTTPS virtual server, change it and remove it.
#
# The program uses a simulated device, so it needs no address and no password. It changes only the
# objects that it creates.
#
#   ruby https_listener.rb

require "bigip"

Ltm = BigIP::Model::Ltm
SERVER = "/Common/192.0.2.21:8080"
POOL = Ltm::Pool.ref("/Common/shop")
TLS = Ltm::ProfileClientSsl.ref("/Common/shop-tls")
LISTENER = Ltm::Virtual.ref("/Common/shop-https")

def create(device)
  # Put all the objects in one transaction. The device creates all of them, or none.
  tx = device.transaction(request_id: "shop-create")

  # The pool sends the traffic to one web server.
  tx.add(POOL) { |pool| pool.load_balancing_mode = :round_robin }
  tx.add(device.key("ltm/pool", POOL.name).part("ltm/pool/members", SERVER), address: "192.0.2.21", ratio: 1)

  # The client SSL profile has the site name that a browser asks for.
  # It uses the certificate and key of its parent profile, which each device has.
  tx.add(TLS) { |profile| profile.server_name = "shop.example.test" }

  # The virtual server receives the HTTPS traffic and sends it to the pool.
  tx.add(LISTENER) do |server|
    server.destination = "/Common/192.0.2.10:443"
    server.ip_protocol = :tcp
    server.default_pool = POOL
  end
  # The profile is for the connections from the clients.
  tx.add(device.key("ltm/virtual", LISTENER.name).part("ltm/virtual/profiles", TLS.name), context: "clientside")

  # Read the device, then make sure that nothing blocks the change. The preview writes nothing.
  tx.load
  preview = tx.preview
  abort preview.blockers.map(&:message).join("\n") unless preview.ready?
  # Write the change.
  abort "the device did not create the objects" unless tx.commit.committed?
end

def show(device)
  # Read the virtual server again, and follow its link to the pool.
  listener = device.load(LISTENER, follow: ["default-pool"]).fetch(Ltm::Virtual, LISTENER.name)
  # Read the client SSL profile.
  tls = device.load(TLS).fetch(Ltm::ProfileClientSsl, TLS.name)
  # Each line has the address, the site name, and the web server with its ratio.
  listener.default_pool.members.each do |name, member|
    puts "#{listener.destination} #{tls.server_name} -> #{name} ratio #{member.ratio}"
  end
end

def change(device)
  # Change the site name of the profile and the ratio of the member, in one transaction.
  tx = device.transaction(request_id: "shop-change")
  tx.edit(TLS) { |profile| profile.server_name = "store.example.test" }
  tx.edit(POOL) { |pool| pool.members[SERVER].ratio = 3 }
  abort "the device did not change the objects" unless tx.commit.committed?
end

def remove(device)
  # Delete the virtual server first, because it uses the profile and the pool.
  tx = device.transaction(request_id: "shop-remove")
  [LISTENER, TLS, POOL].each { |object| tx.delete(object) }
  abort "the device did not remove the objects" unless tx.commit.committed?
end

# The simulated device has one pool, which belongs to another application.
simulator = BigIP::FixtureDevice.with_pool("/Common/other", [["/Common/web9:80", 1]])
adaptor = BigIP::Adaptor.open({ "edge" => BigIP::RestDriver.new(BigIP::Connection.fixture(simulator)) })
device = adaptor.device("edge")
create(device)
show(device)
change(device)
show(device)
remove(device)
# Read the names again. Only the pool of the other application stays.
left = device.names(Ltm::Virtual) + device.names(Ltm::Pool)
puts "After the removal: #{left.map(&:name).join(' ')}"
