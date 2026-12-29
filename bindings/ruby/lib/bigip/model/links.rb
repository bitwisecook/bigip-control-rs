# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  module Model
    # One link of a field, with its state.
    class Link
      # The full name of the target, also of one that is not in the view. Nil if the field is not set.
      attr_reader :name
      # Why the link leads to no object: :not_configured, :not_found or :not_loaded. Else nil.
      attr_reader :reason
      # The error that #object raises, or nil.
      attr_reader :error

      def initialize(view, name, key, reason, error) # :nodoc:
        @view = view
        @name = name
        @key = key
        @reason = reason&.tr("-", "_")&.to_sym
        @error = error
        freeze
      end

      # True if the view has the target.
      def found?
        !@key.nil?
      end

      # The object. Raises the error of a link that leads to no object.
      def object
        raise @error if @error

        Kinds.object(@view, @key)
      end

      def inspect
        "#<#{self.class} #{name.inspect} #{reason || :found}>"
      end
    end

    # The objects that a field links to, in the order of the device. It is Enumerable. An object
    # that is not in the view raises its error when the program gets to it, so a list is never
    # short without a sign.
    class Links
      include Enumerable

      def initialize(view, key, field, through = nil, kind = nil) # :nodoc:
        @view = view
        @key = key
        @field = field
        @through = through
        @links = Kinds.links(view, key, field, through, kind)
        freeze
      end

      # The objects of one kind, such as <tt>server.profiles.of(BigIP::Model::Ltm::ProfileClientSsl)</tt>.
      # An object that the load did not read is an error only if it can have this kind.
      def of(type)
        Links.new(@view, @key, @field, @through, type::KIND)
      end

      def each
        return enum_for(:each) { size } unless block_given?

        @links.each { |link| yield link.object }
        self
      end

      # The full name of each object, also of one that the load did not read.
      def names
        @links.map(&:name)
      end

      def size
        @links.size
      end
      alias length size

      def empty?
        @links.empty?
      end

      # The object at an index, or with a full name. Nil if there is none.
      def [](index)
        link = index.is_a?(Integer) ? @links[index] : @links.find { |found| found.name == index }
        link&.object
      end

      def last
        self[-1]
      end

      def inspect
        "#<#{self.class} #{@field} #{names}>"
      end
    end

    # The rule for the monitors of a pool, a member or a node.
    class MonitorRule
      # The Links to the monitors of a rule that a view gave. Nil for a rule of the program.
      attr_reader :monitors

      # The rule that takes the monitors of the owner: the pool of a member, or the default.
      def self.inherited_rule
        new("default")
      end

      # Each of the monitors must succeed.
      def self.all(*monitors)
        new(names(monitors).join(" and "))
      end

      # At least this number of the monitors must succeed.
      def self.at_least(minimum, *monitors)
        new("min #{minimum} of { #{names(monitors).join(' ')} }")
      end

      def self.names(monitors)
        found = monitors.flatten.map { |monitor| Kinds.name_of(monitor) }
        raise ArgumentError, "a rule needs a monitor" if found.empty?

        found
      end
      private_class_method :names

      def initialize(text, monitors = nil)
        @text = text.dup.freeze
        @monitors = monitors
        freeze
      end

      # :inherit, :disabled, :all_of or :at_least.
      def mode
        MonitorPolicy.parse(@text).mode
      end

      # The number of monitors that must succeed, or nil if each must.
      def minimum
        MonitorPolicy.parse(@text).minimum
      end

      def ==(other)
        other.is_a?(MonitorRule) && to_s == other.to_s
      end
      alias eql? ==

      def hash
        [MonitorRule, @text].hash
      end

      # The rule in the syntax of the BIG-IP.
      def to_s
        @text
      end

      def inspect
        "#<#{self.class} #{@text}>"
      end
    end

    # An object with a link to another one.
    class User
      # The object, or the part of an object, that has the link.
      attr_reader :object
      # The catalogue name of the field of the link.
      attr_reader :field

      def initialize(object, field) # :nodoc:
        @object = object
        @field = field
        freeze
      end

      # The object that has the user as a part, or the user itself.
      def owner
        found = object
        while (parent = found.parent)
          found = parent
        end
        found
      end

      def inspect
        "#<#{self.class} #{object.inspect} #{field}>"
      end
    end

    # Each object of a view that links to one object. It is Enumerable over User.
    class Users
      include Enumerable

      def initialize(users, complete) # :nodoc:
        @users = users.freeze
        @complete = complete
        freeze
      end

      # Whether the load read every kind that can have such a link. If not, an empty list is no proof.
      def complete?
        @complete
      end

      def each(&block)
        return enum_for(:each) { size } unless block

        @users.each(&block)
        self
      end

      def size
        @users.size
      end
      alias length size

      def empty?
        @users.empty?
      end

      def inspect
        "#<#{self.class} #{@users} complete=#{@complete}>"
      end
    end
  end
end
