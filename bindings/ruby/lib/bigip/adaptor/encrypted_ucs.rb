# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # The acknowledged archive and its reviewed physical member.
  class EncryptedUCSRequest
    attr_reader :member, :version, :build, :name, :size, :sha256

    def initialize(member:, version:, build:, name:, size:, sha256:)
      @member = String(member).dup.freeze
      @version = String(version).dup.freeze
      @build = String(build).dup.freeze
      @name = String(name).dup.freeze
      raise TypeError, "size must be an Integer" unless size.is_a?(Integer)
      @size = size
      @sha256 = String(sha256).dup.freeze
      freeze
    end
  end

  # The physical member and verified bytes delivered into staging.
  class EncryptedUCSReceipt
    attr_reader :member, :version, :build, :size, :sha256

    def initialize(member, version, build, size, sha256) # :nodoc:
      @member = member.freeze
      @version = version.freeze
      @build = build.freeze
      @size = size
      @sha256 = sha256.freeze
      freeze
    end
  end
end
