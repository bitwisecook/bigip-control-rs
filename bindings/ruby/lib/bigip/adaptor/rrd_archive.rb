# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "native"

module BigIP
  # The original bytes and verified receipt from Device#rrd_archive.
  class RrdArchive
    # The owned, frozen binary image of a round-robin database.
    attr_reader :bytes

    # Physical origin, dataset, consistency method, length and SHA-256.
    attr_reader :receipt

    def initialize(bytes, receipt) # :nodoc:
      @bytes = bytes.freeze
      @receipt = AdaptorNative.deep_freeze(receipt)
      freeze
    end
  end
end
