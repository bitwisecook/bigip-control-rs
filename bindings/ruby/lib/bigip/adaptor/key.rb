# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # The key of an object: its catalogue kind and its full name. Two keys with the same kind, name
  # and parent are equal.
  class Key
    # The +parent+ is the Key of the object that has a part, or nil.
    attr_reader :kind, :name, :parent

    # The Key of a part, such as a member of a pool: "ltm/pool/members" and "/Common/web1:80".
    # Transaction#add and Transaction#delete take it. No I/O.
    def part(kind, name)
      native_part(kind, name)
    end

    def ==(other)
      other.is_a?(Key) && kind == other.kind && name == other.name && parent == other.parent
    end
    alias eql? ==

    def hash
      [Key, kind, name, parent].hash
    end

    def to_s
      "#{kind} #{name}"
    end

    def inspect
      "#<#{self.class} #{kind} #{name}>"
    end
  end
end
