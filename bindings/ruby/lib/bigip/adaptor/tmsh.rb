# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "../driver/tmsh"
require_relative "managed"

module BigIP
  class ReadAdaptor
    # Reads any component of tmsh into a TmshOutput. The driver can use SSH or iControl REST, or
    # it can be a CustomRestDriver. Raises ArgumentError if it reads an archive, and BindingError
    # if the TmshQuery is not valid or tmsh refuses it.
    def tmsh(query)
      raise TypeError, "expected a TmshQuery, not #{query.class}" unless query.is_a?(TmshQuery)

      refuse_archive
      TmshOutput.new(@client.invoke("tmsh_read", driver: @configuration, query: query.to_h))
    end

    # Returns a TmshWriter for this device. The limit is the longest time for one change, in
    # seconds. Over iControl REST, a request also has the limit of its connection. Opens no
    # connection. Raises ArgumentError if the driver reads an archive.
    def tmsh_writer(limit: 30)
      refuse_archive
      TmshWriter.new(@client, self, @configuration, @secrets, limit)
    end

    private

    def refuse_archive
      raise ArgumentError, "an archive has no tmsh" if @configuration.fetch(:kind) == "archive"
    end
  end
end
