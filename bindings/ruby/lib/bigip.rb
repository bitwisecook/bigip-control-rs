# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "bigip/error"
require_relative "bigip/envelope"
require_relative "bigip/transport/exchange"
require_relative "bigip/transport/tls"
require_relative "bigip/transport/http_probe"
require_relative "bigip/driver/rest"
require_relative "bigip/driver/declared"
require_relative "bigip/driver/tmsh"
require_relative "bigip/model/types"
require_relative "bigip/adaptor/adaptor"
require_relative "bigip/adaptor/logs"
require_relative "bigip/adaptor/inventory"
require_relative "bigip/document/documents"
require_relative "bigip/application/release"
require_relative "bigip/estate/deployment"
require_relative "bigip/secret/secrets"
require_relative "bigip/profile/timing"
require_relative "bigip/profile/connections"
require_relative "bigip/profile/rrd"

# Reads BIG-IP configurations, and plans and makes changes, in this process.
module BigIP
  # Runs one operation of the binding protocol that needs no device, and returns its result. The
  # hashes have string keys. Raises BindingError if the library refuses it.
  #
  #   policy = BigIP.invoke("monitor_policy", "/Common/tcp")
  #   puts policy.fetch("mode")
  def self.invoke(operation, input)
    Protocol.invoke(operation, input)
  end
end
