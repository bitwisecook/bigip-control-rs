# SPDX-License-Identifier: MIT

require "bigip"

connection = BigIP::Connection.https("127.0.0.1:#{ENV.fetch('BIGIP_REST_FIXTURE_PORT')}", "reader", verify_tls: false)
driver = BigIP::RestDriver.new(connection)
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { "fixture" })

STDIN.each_line do |line|
  probe, method, template, *parameters = line.chomp.split("\t")
  route = driver.route(template, *parameters, providers: providers)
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
