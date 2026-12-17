# SPDX-License-Identifier: MIT

require "bigip"

client = BigIP::Client.new
STDIN.set_encoding(Encoding::UTF_8)
STDIN.each_line do |line|
  template, *parameters = line.chomp.split("\t")
  puts client.rest_request_target(template, *parameters)
end
