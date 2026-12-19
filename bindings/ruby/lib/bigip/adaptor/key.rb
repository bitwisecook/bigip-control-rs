# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # The key of an object: its catalogue kind and its full name. Two keys with the same kind and
  # name are equal.
  class Key
    attr_reader :kind, :name

    def ==(other)
      other.is_a?(Key) && kind == other.kind && name == other.name
    end
    alias eql? ==

    def hash
      [Key, kind, name].hash
    end

    def to_s
      "#{kind} #{name}"
    end

    def inspect
      "#<#{self.class} #{kind} #{name}>"
    end
  end
end
