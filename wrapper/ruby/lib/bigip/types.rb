# SPDX-License-Identifier: MIT

require "ipaddr"

module BigIP
  # A fully qualified administrative folder, including its partition.
  class Folder
    attr_reader :partition, :segments

    def initialize(path)
      components = path.split("/", -1)
      unless components.shift == "" && !components.empty? &&
             components.none? { |part| ["", ".", ".."].include?(part) }
        raise ArgumentError, "expected a fully qualified BIG-IP folder"
      end

      @partition = components.shift.freeze
      @segments = components.each(&:freeze).freeze
      freeze
    end

    # The containing folder, or nil at the partition root.
    def parent
      return if segments.empty?

      self.class.new("/#{([partition] + segments[0...-1]).join('/')}")
    end

    def to_s
      "/#{([partition] + segments).join('/')}"
    end
  end

  # A qualified BIG-IP object name and its containing folder.
  class ObjectPath
    attr_reader :folder, :name

    def initialize(path)
      folder, _, name = path.rpartition("/")
      if ["", ".", ".."].include?(name)
        raise ArgumentError, "expected a qualified BIG-IP object name"
      end

      @folder = Folder.new(folder)
      @name = name.freeze
      freeze
    end

    def partition
      folder.partition
    end

    def to_s
      "#{folder}/#{name}"
    end
  end

  # A pool's inherited, disabled, all-of or quorum monitor selection.
  class MonitorPolicy
    # One of :inherit, :disabled, :all_of or :at_least.
    attr_reader :mode
    # An integer for quorum policies, or nil.
    attr_reader :minimum
    # The monitored ObjectPath values in expression order.
    attr_reader :monitors

    # Decode the shared monitor policy projection.
    def self.from_projection(fields)
      monitors = fields.fetch("monitors", []).map { |path| ObjectPath.new(path) }
      new(mode: fields.fetch("mode").to_sym, minimum: fields["minimum"], monitors: monitors)
    end

    def initialize(mode:, minimum:, monitors:)
      @mode = mode
      @minimum = minimum
      @monitors = monitors.dup.freeze
      freeze
    end
  end

  # A host or IP address, with its independent BIG-IP scope and service.
  class Endpoint
    attr_reader :port, :port_spelling, :route_domain, :folder, :ip, :hostname

    def initialize(source, fields)
      @source = source.dup.freeze
      address = fields.fetch("address")
      if fields.fetch("family")
        @ip = IPAddr.new(address).freeze
      else
        @hostname = address.freeze
      end
      @port = fields.fetch("port")
      @port_spelling = fields.fetch("port_spelling")&.freeze
      @route_domain = fields.fetch("route_domain")
      @folder = Folder.new(fields.fetch("folder")) if fields["folder"]
      freeze
    end

    # The IPAddr or hostname string, whichever names this endpoint.
    def address
      ip || hostname
    end

    def partition
      folder&.partition
    end

    # The original BIG-IP spelling, including any wildcard.
    def to_s
      @source
    end
  end
end
