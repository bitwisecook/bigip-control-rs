# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "ipaddr"

module BigIP
  # An IP address with an optional route domain, such as <tt>10.0.0.1%5</tt>. It is frozen.
  class Address
    # The IPAddr.
    attr_reader :ip
    # The number of the route domain. Nil is the default route domain of the partition.
    attr_reader :route_domain

    # Reads the text of the BIG-IP. <tt>any</tt> and <tt>any6</tt> are every address. Raises
    # IPAddr::InvalidAddressError for another text.
    def self.parse(text)
      ip, separator, domain = text.partition("%")
      ip = { "any" => "0.0.0.0", "any6" => "::" }.fetch(ip, ip)
      raise IPAddr::InvalidAddressError, "#{text} is not an address" if ip.include?("/")

      new(ip, separator.empty? ? nil : Integer(domain, 10))
    end

    def initialize(ip, route_domain = nil)
      @ip = (ip.is_a?(IPAddr) ? ip : IPAddr.new(ip)).freeze
      @route_domain = route_domain
      freeze
    end

    def ==(other)
      other.is_a?(Address) && ip == other.ip && route_domain == other.route_domain
    end
    alias eql? ==

    def hash
      [Address, ip, route_domain].hash
    end

    def to_s
      route_domain ? "#{ip}%#{route_domain}" : ip.to_s
    end

    def inspect
      "#<#{self.class} #{self}>"
    end
  end

  # Where a monitor sends its probes, such as <tt>*:80</tt> or <tt>192.0.2.5:*</tt>. It is frozen.
  class ProbeTarget
    # The Address. Nil is the address of the member or the node that uses the monitor.
    attr_reader :address
    # The number of the port. Nil is the port of the member.
    attr_reader :port

    # Whether the text has no port, such as <tt>*</tt> for a monitor of the type +icmp+.
    def bare?
      @bare
    end

    # Reads the text of the BIG-IP. Raises an ArgumentError for another text.
    def self.parse(text)
      leaf = text.rpartition("/").last
      six = leaf.start_with?("*.") || leaf.count(":") > 1
      host, separator, port = leaf.rpartition(six ? "." : ":")
      return new(leaf == "*" ? nil : Address.parse(leaf), bare: true) if separator.empty?

      new(host == "*" ? nil : Address.parse(host), port == "*" ? nil : Integer(port, 10))
    end

    def initialize(address = nil, port = nil, bare: false)
      @address = address.nil? || address.is_a?(Address) ? address : Address.parse(address)
      raise ArgumentError, "#{port} is not the port of this target" if port && (bare || !(0..65_535).cover?(port))

      @port = port
      @bare = bare
      freeze
    end

    def ==(other)
      other.is_a?(ProbeTarget) && address == other.address && port == other.port && bare? == other.bare?
    end
    alias eql? ==

    def hash
      [ProbeTarget, address, port, bare?].hash
    end

    def to_s
      host = address ? address.to_s : "*"
      bare? ? host : "#{host}#{address&.ip&.ipv6? ? "." : ":"}#{port || "*"}"
    end

    def inspect
      "#<#{self.class} #{self}>"
    end
  end

  # An address and the number of its fixed bits, such as <tt>10.0.0.1%5/8</tt>. It keeps the bits of
  # a host. It is frozen.
  class Network
    # The Address.
    attr_reader :address
    # The number of fixed bits.
    attr_reader :prefix

    # Whether the text has no length, such as <tt>10.0.0.1</tt> or <tt>any</tt>. BIG-IP keeps
    # <tt>10.0.0.1</tt> and <tt>10.0.0.1/32</tt> as two entries of a list, so they are not equal.
    def bare?
      @bare
    end

    # Reads the text of the BIG-IP. A text without a length is one address, and <tt>any</tt> is
    # every address. Raises an ArgumentError for another text.
    def self.parse(text)
      address, separator, length = text.partition("/")
      found = Address.parse(address)
      whole = address.start_with?("any") ? 0 : bits(found)
      return new(found, whole, bare: true) if separator.empty?

      new(found, Integer(length, 10))
    end

    def self.bits(address) # :nodoc:
      address.ip.ipv4? ? 32 : 128
    end

    def initialize(address, prefix, bare: false)
      @address = address.is_a?(Address) ? address : Address.parse(address)
      unless (0..self.class.bits(@address)).cover?(prefix)
        raise ArgumentError, "#{@address} has no prefix of #{prefix} bits"
      end

      @prefix = prefix
      @bare = bare
      freeze
    end

    # The IPAddr of the network, without the route domain and without the bits of a host.
    def to_ipaddr
      address.ip.dup.mask(prefix)
    end

    # Whether an IPAddr, an Address or a text is in the network. It does not compare the route domain.
    def include?(other)
      ip = other.is_a?(Address) ? other.ip : other
      ip = IPAddr.new(ip) unless ip.is_a?(IPAddr)
      ip.family == address.ip.family && to_ipaddr.include?(ip)
    end
    alias === include?

    def ==(other)
      other.is_a?(Network) && address == other.address && prefix == other.prefix && bare? == other.bare?
    end
    alias eql? ==

    def hash
      [Network, address, prefix, bare?].hash
    end

    def to_s
      return address.to_s if bare? && prefix == self.class.bits(address)
      return "#{address}/#{prefix}" unless bare? && prefix.zero? && address.ip.to_i.zero?

      address.to_s.sub(/\A[^%]+/, address.ip.ipv4? ? "any" : "any6")
    end

    def inspect
      "#<#{self.class} #{self}>"
    end
  end
end
