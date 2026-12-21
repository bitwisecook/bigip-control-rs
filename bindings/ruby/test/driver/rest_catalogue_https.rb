# SPDX-License-Identifier: MIT

require "bigip"

driver = BigIP::IControlRest.new(
  host: "127.0.0.1", username: "reader", password: "fixture",
  port: Integer(ENV.fetch("BIGIP_REST_FIXTURE_PORT"), 10), verify_tls: false
)
client = BigIP::Client.new

STDIN.each_line do |line|
  probe, method, template, *parameters = line.chomp.split("\t")
  route = driver.route(client, template, *parameters)
  query = { "$select" => "fullPath,generation", "name" => "a & b", "probe" => probe }
  operation = { "GET" => :get, "HEAD" => :head, "OPTIONS" => :options }.fetch(method)
  response = route.public_send(operation, query)
  status, body = method == "HEAD" ? [403, "".b] : [200, " \x00\xff\n".b]
  unless response.status == status && response.body == body &&
         response.header_values("x-fixture") == %w[first second]
    abort "#{method} #{template}: unexpected response"
  end
  puts probe
end
