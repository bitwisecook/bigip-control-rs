# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "native"
require_relative "../transport/connection"
require_relative "../driver/drivers"
require_relative "providers"
require_relative "device"
require_relative "key"
require_relative "../model/kinds"
require_relative "view"
require_relative "claim"
require_relative "preview"
require_relative "transaction"
require_relative "run"
require_relative "as3"
require_relative "fixture"

module BigIP
  # The front door, in the native module of the gem:
  #
  #   https = BigIP::Connection.https("bigip.example:443", "admin")
  #   providers = BigIP::Providers.in_memory(credentials: ->(_authority, account) { ENV.fetch("BIGIP_PASSWORD") })
  #   adaptor = BigIP::Adaptor.open({ "east-a" => BigIP::RestDriver.new(https) }, providers: providers)
  #   device = adaptor.device("east-a")
  #   pool = device.key("ltm/pool", "/Common/checkout")
  #   view = device.load(keys: [pool])
  #   tx = device.transaction(request_id: "change-1")
  #   tx.set(pool, ["members", "/Common/web1:80", "ratio"], 5)
  #   outcome = tx.commit(timeout: 30)
  #
  # A wait takes +timeout:+ in seconds, which is the limit of its call. The limit ends the wait and
  # raises WaitTimeoutError, and never ends the run: tx.run then gives the run, and run.outcome
  # waits again. Each wait releases the GVL, so other Ruby threads run. Thread#raise,
  # Thread#kill, Timeout.timeout and Ctrl-C end a wait promptly with their own exception, and the
  # run continues in the same way. An exchange, a resolver and a credentials function always
  # run in a Ruby thread of the binding with the name "bigip-callbacks". Each call has its own
  # thread, so they must be safe in threads. The end of a wait does not stop such a call.

  # An open adaptor. Adaptor.open gives it.
  class Adaptor
    # Opens an adaptor. The drivers are a Hash from each authority to a configuration driver,
    # an ArchiveDriver, or an Array of live drivers in order. A configuration read uses the next driver only when
    # the one before it did not send. A write goes through the first driver that carries the whole
    # change. When no driver carries it, it runs as ordered groups, which need
    # Transaction#accept_ordered. A live Array may include TmctlDriver alongside REST and tmsh drivers.
    # Two keys with the same name raise InvalidError,
    # code bigip.adaptor.duplicate. Without providers, the journal is in memory. Raises LoadError
    # if the gem has no native module for this Ruby.
    def self.open(drivers, providers: nil)
      unless drivers.is_a?(Hash)
        raise TypeError, "the drivers are a Hash from each authority to a driver or an Array of drivers"
      end
      unless providers.nil? || providers.is_a?(Providers)
        raise TypeError, "expected BigIP::Providers, not #{providers.class}"
      end

      AdaptorNative.load_native
      seen = {}
      entries = drivers.map do |authority, value|
        name = authority.to_s
        if seen[name]
          raise ErrorRecord.build({ "class" => "invalid", "code" => "bigip.adaptor.duplicate",
                                    "message" => "#{name} has drivers twice" }, nil)
        end

        seen[name] = true
        list = value.is_a?(Array) ? value : [value]
        raise ArgumentError, "give #{name} a driver" if list.empty?

        [name, list.map { |driver| native_driver(driver) }]
      end
      native_open(entries, providers&.to_native)
    end

    def self.native_driver(driver)
      case driver
      when RestDriver, TmshDriver, TmctlDriver, ArchiveDriver then driver.to_native
      when TmuiDriver
        raise TypeError, "a TmuiDriver goes to the tmui: option of RestDriver or TmshDriver"
      else
        raise TypeError, "an authority takes a RestDriver, TmshDriver, TmctlDriver, ArchiveDriver or an Array of them, " \
                         "not #{driver.class}"
      end
    end
    private_class_method :native_driver

    # The Device of an authority. No I/O.
    def device(authority)
      native_device(authority.to_s)
    end

    # Finds a Run by its ID, from this or another process.
    def run(id)
      native_run(id.to_s)
    end

    # Continues each run of the journal that has no final outcome. Returns each RunStatus.
    def recover
      native_recover
    end

    def inspect
      "#<#{self.class}>"
    end
  end
end
