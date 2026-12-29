# SPDX-License-Identifier: MIT

require "ipaddr"

module BigIP
  # A qualified folder path that includes the partition.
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

    # The parent folder, or nil for the root folder of the partition.
    def parent
      return if segments.empty?

      self.class.new("/#{([partition] + segments[0...-1]).join('/')}")
    end

    def to_s
      "/#{([partition] + segments).join('/')}"
    end
  end

  # The qualified path of an object.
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

    def inspect
      "#<#{self.class} #{self}>"
    end

    def partition
      folder.partition
    end

    def to_s
      "#{folder}/#{name}"
    end
  end

  # How a pool selects its monitors.
  class MonitorPolicy
    # One of :inherit, :disabled, :all_of or :at_least.
    attr_reader :mode
    # The number of monitors that must succeed for :at_least, or nil.
    attr_reader :minimum
    # The monitors as ObjectPath values, in the order of the expression.
    attr_reader :monitors

    # Parses a tmsh monitor expression.
    def self.parse(expression)
      from_projection(Protocol.invoke("monitor_policy", expression))
    end

    # Builds the value from the Hash of a result.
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

  # An IP address or a hostname, with an optional folder, route domain and port.
  class Endpoint
    attr_reader :port, :port_spelling, :route_domain, :folder, :ip, :hostname

    # Parses one BIG-IP endpoint.
    def self.parse(source)
      new(source, Protocol.invoke("endpoint_parse", source))
    end

    # Parses a list of endpoints. The order does not change.
    def self.parse_all(sources)
      sources.zip(Protocol.invoke("endpoint_parse", sources)).map { |source, fields| new(source, fields) }
    end

    def initialize(source, fields)
      @source = source.dup.freeze
      address = fields.fetch("address")
      @ip, @hostname = if fields.fetch("family")
                         [IPAddr.new(address).freeze, nil]
                       else
                         [nil, address.freeze]
                       end
      @port = fields.fetch("port")
      @port_spelling = fields.fetch("port_spelling")&.freeze
      @route_domain = fields.fetch("route_domain")
      @folder = fields["folder"] && Folder.new(fields.fetch("folder"))
      freeze
    end

    # The IPAddr, or the hostname if the address is not an IP address.
    def address
      ip || hostname
    end

    def inspect
      "#<#{self.class} #{self}>"
    end

    def partition
      folder&.partition
    end

    # True if the folder, the address, the route domain and the port number are equal. The spelling
    # does not count. No route domain is not route domain 0.
    def ==(other)
      other.is_a?(Endpoint) && parts == other.parts
    end
    alias eql? ==

    def hash
      parts.hash
    end

    # The original text of the endpoint.
    def to_s
      @source
    end

    protected

    def parts
      [@folder&.to_s, @hostname || @ip.to_s, @route_domain, @port]
    end
  end
end
