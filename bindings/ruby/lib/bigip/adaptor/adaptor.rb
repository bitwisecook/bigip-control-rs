# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "native"
require_relative "profile"
require_relative "providers"
require_relative "device"
require_relative "key"
require_relative "view"
require_relative "claim"
require_relative "preview"
require_relative "transaction"
require_relative "run"
require_relative "fixture"

module BigIP
  # The front door, in the native module of the gem:
  #
  #   adaptor = BigIP::Adaptor.open({ "east-a" => BigIP::Profile.rest(driver) })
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
  # run continues in the same way. A driver and a resolver always run in the Ruby thread
  # "bigip-callbacks" of the binding.

  # An open adaptor. Adaptor.open gives it.
  class Adaptor
    # Opens an adaptor. The profiles are a Hash from each authority to a Profile. Without
    # providers, the journal is in memory. Raises LoadError if the gem has no native module for
    # this Ruby.
    def self.open(profiles, providers: nil)
      raise TypeError, "the profiles are a Hash from each authority to a BigIP::Profile" unless profiles.is_a?(Hash)
      unless providers.nil? || providers.is_a?(Providers)
        raise TypeError, "expected BigIP::Providers, not #{providers.class}"
      end

      AdaptorNative.load_native
      entries = profiles.map do |authority, profile|
        raise TypeError, "expected a BigIP::Profile, not #{profile.class}" unless profile.is_a?(Profile)

        profile.to_native(authority.to_s)
      end
      native_open(entries, providers&.to_native)
    end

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
