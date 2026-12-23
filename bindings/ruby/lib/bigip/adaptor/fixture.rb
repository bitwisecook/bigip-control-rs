# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "native"

module BigIP
  # A device in memory with one pool, for tests. Give it to Connection.fixture, or answer the
  # requests of your own exchange with #answer.
  class FixtureDevice
    # The members are pairs of a full name and a ratio, or a Hash.
    def self.with_pool(pool, members)
      AdaptorNative.load_native
      native_with_pool(pool, members)
    end

    # A copy that verifies its transport, so it carries secrets.
    def verified
      native_verified
    end

    def add_monitor(name, interval)
      native_add_monitor(name, interval)
    end

    # Adds an access profile, applied, with a policy of two items: "<profile>_ent" with the
    # caption "Start", and "<profile>_end" with "Allow". A change of an item is an apply cycle,
    # so with another change it makes a switch.
    def add_portal(profile)
      native_add_portal(profile)
    end

    # Adds a virtual server that uses the profile, so traffic uses it.
    def serve(virtual_server, profile)
      native_serve(virtual_server, profile)
    end

    # The number of profiles of a virtual server.
    def virtual_profiles(virtual_server)
      native_virtual_profiles(virtual_server)
    end

    # The number of lock and token data groups on the device.
    def locks
      native_locks
    end

    # The ratio of a member, or nil.
    def ratio(pool, member)
      native_ratio(pool, member)
    end

    # True once a monitor has a password. The fixture never gives it back.
    def password?(monitor)
      native_has_password(monitor)
    end

    def commits
      native_commits
    end

    # The number of requests that were not a GET.
    def writes
      native_writes
    end

    # Gives a RestRequest that your exchange got to the fixture, during that call of the exchange.
    # Returns the status, the headers and the body, which the exchange can return.
    def answer(request)
      native_answer(request)
    end

    def inspect
      "#<#{self.class}>"
    end
  end
end
