# SPDX-License-Identifier: MIT

require "bigip"

STDIN.set_encoding(Encoding::UTF_8)
STDIN.each_line do |line|
  template, *parameters = line.chomp.split("\t")
  puts BigIP::RestRoute.request_target(template, *parameters)
end
