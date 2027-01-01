# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require_relative "../adaptor/native"
require_relative "types"
require_relative "values"
require_relative "links"
require_relative "edits"

module BigIP
  # The generated classes of the model.
  #
  # <tt>bigip-control-generate ruby</tt> writes one file for each module of the catalogue, such as
  # <tt>bigip/model/ltm</tt> with the module BigIP::Model::Ltm. Ruby loads the file at the first use
  # of the module. Each kind has a class, and each kind that the library can manage also has an edit
  # class:
  #
  #   ltm = BigIP::Model::Ltm
  #   view = device.load(ltm::Virtual, follow: ["default_pool"])
  #   pool = view.fetch(ltm::Virtual, "/Common/web").default_pool
  #   pool.members["/Common/web1:80"].ratio     # an Integer, or nil when it is not set
  #
  #   tx.edit(pool) do |edit|
  #     edit.description = "checkout"
  #     edit.members["web1:80"].ratio = 5
  #     edit.clear_min_active_members
  #   end
  #
  # A field gives nil when it is not set. A field that the load did not read, or that the source does
  # not give, raises a BigIP::Error, so an absent value never looks empty. A word of the catalogue is
  # a Symbol, such as <tt>:round_robin</tt>, and a word that this version does not know is a String.
  # Each field is a real method, and each object is frozen: there is no method_missing.
  # sig/bigip/model has the signatures.
  module Model
    # An object of a View. View#all, View#[] and the links give it.
    class KindObject
      # The kind, such as "ltm/pool".
      KIND = ""
      # "manage", "read" or "refer".
      ACCESS = "refer"
      # For each field with a set of words, the word of the BIG-IP by its symbol.
      WORDS = {}.freeze

      # The words that this version knows for a field: a Hash from each symbol to the word of the
      # BIG-IP, such as <tt>{ round_robin: "round-robin" }</tt>.
      def self.words(field)
        self::WORDS.fetch(field.to_sym) { raise ArgumentError, "#{self::KIND} has no words for #{field}" }
      end

      # The Key of the object of this kind with the full name. It needs no device, and the object does
      # not have to exist.
      def self.ref(name = "")
        AdaptorNative.load_native
        AdaptorNative.key(self::KIND, name)
      end

      def initialize(view, observation) # :nodoc:
        unless self.class::KIND.empty? || observation.key.kind == self.class::KIND
          Kernel.raise TypeError, "#{self.class} reads #{self.class::KIND}, not #{observation.key.kind}"
        end

        @view = view
        @observation = observation
        freeze
      end

      # The View that the object came from.
      attr_reader :view
      # The Observation: the facts, with the driver and the state of each field.
      attr_reader :observation

      # The Key: the kind and the name. Each call that takes a Key also takes the object.
      def ref
        @observation.key
      end

      # The kind, such as "ltm/pool".
      def kind
        @observation.key.kind
      end

      # The full name, such as "/Common/web". It is empty for the only object of its kind.
      def name
        @observation.key.name
      end

      # The object that has this one as a part, or nil.
      def parent
        key = @observation.key.parent
        key && Kinds.object(@view, key)
      end

      # Each object of the view that links to this one, as Users.
      def used_by
        entries, complete = @view.native_handle.users(@observation.key)
        users = entries.map { |_, key, field| User.new(Kinds.object(@view, key), field) }
        Users.new(users, complete)
      end

      # The Field of a catalogue name, such as "default-pool". A Field that the source did not give
      # has the state :unread. It never raises.
      def field_state(field)
        @observation.field(field) || Kinds.unread(field)
      end

      # The value of a field with a set of words, as the BIG-IP writes it: "round-robin" and not
      # :round_robin. A list field gives an Array.
      def word(field)
        words = self.class.words(field)
        text = ->(value) { value.is_a?(Symbol) ? words.fetch(value) : value }
        value = public_send(field)
        value.is_a?(Array) ? value.map(&text) : text.call(value)
      end

      # The edit of the object, for Transaction#edit.
      def _edit(tx) # :nodoc:
        Kinds.edit_class(kind).new(tx, self)
      end

      # Two objects are equal if they have the same key and the same facts.
      def ==(other)
        other.class == self.class && other.ref == ref && other.observation.fields == @observation.fields
      end
      alias eql? ==

      def hash
        [self.class, @observation.key].hash
      end

      def inspect
        owner = @observation.key.parent
        "#<#{self.class} #{name}#{" of #{owner.name}" if owner}>"
      end
    end

    # Each link of an object, with its state. No method here raises for a link that leads to no
    # object.
    class ObjectLinks
      def initialize(object) # :nodoc:
        @object = object
        freeze
      end

      def inspect
        "#<#{self.class} #{@object.name}>"
      end
    end

    # The method of Sys::FileSslCert that no field has.
    module Certificate
      # Whether the key belongs to the certificate: both have the same public key. Raises if the
      # source does not give one of the two public keys, or if the key has a passphrase.
      def matches?(key)
        unless key.is_a?(KindObject) && key.kind == "sys/file/ssl-key"
          Kernel.raise TypeError, "matches? takes a BigIP::Model::Sys::FileSslKey, not #{key.inspect}"
        end

        view.native_handle.pair?(ref, key.view.native_handle, key.ref)
      end
    end

    # A value that a database variable has and that its range does not permit. It is frozen.
    class OutsideRange
      # The text of the device.
      attr_reader :text

      def initialize(text)
        @text = text
        freeze
      end

      def ==(other)
        other.is_a?(OutsideRange) && text == other.text
      end
      alias eql? ==

      def hash
        [OutsideRange, text].hash
      end
    end

    # The values that the device permits for a database variable. It is frozen.
    class VariableRange
      # <tt>:words</tt>, <tt>:integer</tt>, <tt>:text</tt>, <tt>:address</tt>, <tt>:ports</tt>, or
      # <tt>:other</tt> for a range that the library does not know.
      attr_reader :type
      # The words, for the type <tt>:words</tt>.
      attr_reader :words
      # The limits of an integer, or of the number of characters of a text. Nil is no limit.
      attr_reader :min, :max
      # The range as text, for a person.
      attr_reader :text

      def initialize(type, words, min, max, text) # :nodoc:
        @type = type
        @words = words
        @min = min
        @max = max
        @text = text
        freeze
      end
    end

    # The methods of Sys::Db that no field has. <tt>value</tt> and <tt>default_value</tt> are the text
    # of the device.
    module Variable
      # The value in its own type: true or false, an Integer, an Address, a String for a word, ports
      # or a text, an OutsideRange, or nil for no value. Raises for a secret, and if the source does
      # not give the range, such as an SCF.
      def typed_value
        _typed(false)
      end

      # The default of the device in its own type. Raises as typed_value does.
      def typed_default
        _typed(true)
      end

      # The VariableRange of the device, also for a secret.
      def permits
        VariableRange.new(*view.native_handle.permits(ref))
      end

      private

      def _typed(default)
        type, value = view.native_handle.variable(ref, default)
        case type
        when :address then Address.parse(value)
        when :outside then OutsideRange.new(value)
        else value
        end
      end
    end

    # Builds the classes of each module, and reads and writes their fields. The generated files call it.
    module Kinds # :nodoc:
      TRUE = %w[true yes enabled enable 1].freeze
      BASES = { "sys/db" => Variable, "sys/file/ssl-cert" => Certificate }.freeze
      @classes = {}
      @edits = {}

      class << self
        # The class of a kind. A kind that the catalogue does not have gives KindObject.
        def class_of(kind)
          open(kind)
          @classes.fetch(kind, KindObject)
        end

        def edit_class(kind)
          open(kind)
          @edits.fetch(kind) do
            raise TypeError, "the library cannot change #{kind}: use Transaction#set for a field of it"
          end
        end

        def object(view, key)
          class_of(key.kind).new(view, view.observation(key))
        end

        # The Key of an object, or the Key itself.
        def key_of(target)
          case target
          when KindObject then target.ref
          when Key then target
          else raise TypeError, "expected a BigIP::Key or an object of a View, not #{target.class}"
          end
        end

        # The full name of an object, a Key or a text.
        def name_of(target)
          target.is_a?(KindObject) || target.is_a?(Key) ? target.name : target.to_s
        end

        def links(view, key, field, through, kind)
          entries, = view.native_handle.links(key, field, through, kind)
          entries.reject { |entry| entry[3] == "not-configured" }
                 .map { |name, target, _, reason, error| Link.new(view, name, target, reason, error) }.freeze
        end

        # The Field of a name that the source did not give.
        def unread(name)
          Field.__send__(:new, name.to_s.freeze, :unread, nil, nil)
        end

        # The value of a field, or nil if it is not set. Raises if the view does not have it.
        def value(object, id)
          field = object.observation.field(id)
          return field.value if field&.known?

          object.view.native_handle.check_field(object.ref, id)
          nil
        end

        def read(object, id, convert)
          found = value(object, id)
          return nil if found.nil?

          begin
            convert.call(found)
          rescue ArgumentError, TypeError, BindingError
            raise error("bigip.view.not-recognised", "#{object.ref} #{id}: #{text(found)} does not fit the field")
          end
        end

        def link(object, id)
          name, key, _, reason, error = object.view.native_handle.links(object.ref, id, nil, nil).first.first
          Link.new(object.view, name, key, reason || (key ? nil : "not-configured"), error)
        end

        def target(object, id, words)
          found = link(object, id)
          return found.object unless found.reason == :not_configured
          return nil unless words

          word = value(object, id)
          word.nil? || word == "none" ? nil : words.fetch(word.to_s, word)
        end

        def monitors(object, id)
          found = value(object, id)
          found && MonitorRule.new(text(found), Links.new(object.view, object.ref, id))
        end

        def parts(object, id, kind)
          object.view.native_handle.check_parts(object.ref, id, kind)
          type = class_of(kind)
          object.observation.parts.each_value.with_object({}) do |observation, found|
            found[observation.key.name] = type.new(object.view, observation) if observation.key.kind == kind
          end.freeze
        end

        # The nested blocks of a field, in the order of the device.
        def blocks(object, id, kind)
          object.view.native_handle.check_parts(object.ref, id, kind)
          type = class_of(kind)
          object.observation.blocks.fetch(id, []).map { |observation| type.new(object.view, observation) }.freeze
        end

        def text(value)
          value.is_a?(Array) ? value.map { |item| text(item) }.join(" ") : value.to_s
        end

        def error(code, message, type = "invalid")
          ErrorRecord.build({ "kind" => "error", "class" => type, "code" => code, "message" => message,
                              "retry" => "never", "delivery" => "not-sent", "retryable" => false }, nil)
        end

        # The conversion from the value of an Observation, for a shape with a value.
        def reader(field, words)
          case field.fetch("shape")
          when "integer" then method(:integer)
          when "integer-or-word"
            ->(value) { value.is_a?(Integer) || text(value).match?(/\A-?\d+\z/) ? integer(value) : words.fetch(text(value), text(value)) }
          when "flag", "switch" then ->(value) { value == true || TRUE.include?(text(value).downcase) }
          when "words" then ->(value) { words.fetch(text(value), text(value)) }
          when "time" then ->(value) { Time.at(integer(value)).utc }
          when "address" then ->(value) { Address.parse(text(value)) }
          when "endpoint" then ->(value) { Endpoint.parse(text(value)) }
          when "network" then ->(value) { Network.parse(text(value)) }
          when "target" then ->(value) { ProbeTarget.parse(text(value)) }
          when "list" then list(field.fetch("items"), words)
          else method(:text)
          end
        end

        # The conversion to the value of a Transaction.
        def writer(field, words)
          id = field.fetch("id").freeze
          to = field.fetch("to")
          closed = field.fetch("closed")
          case field.fetch("shape")
          when "flag" then ->(value) { boolean(id, value) }
          when "switch"
            on, off = field.values_at("on", "off")
            ->(value) { boolean(id, value) ? on : off }
          when "integer" then ->(value) { check(id, value, Integer) }
          when "integer-or-word" then ->(value) { value.is_a?(Integer) ? value : word(id, words, value) }
          when "words" then ->(value) { word(id, words, value, closed) }
          when "list"
            lambda do |value|
              raise TypeError, "#{id} takes an Array" unless value.respond_to?(:map)

              value.map { |item| words.empty? ? plain(item) : word(id, words, item, closed) }
            end
          when "time" then ->(value) { check(id, value, Time).to_i }
          when "link" then ->(value) { linked(id, to, value) }
          when "link-or-word"
            ->(value) { value.is_a?(Symbol) ? word(id, words, value) : linked(id, to, value) }
          when "links"
            lambda do |value|
              raise TypeError, "#{id} takes an Array" unless value.respond_to?(:each)

              value.map { |item| linked(id, to, item) }
            end
          when "monitors"
            ->(value) { value.is_a?(Array) ? MonitorRule.all(value).to_s : linked(id, to, value) }
          else method(:plain)
          end
        end

        # Builds the classes of one module of the catalogue into a namespace.
        def build(namespace, module_name)
          AdaptorNative.load_native
          found = JSON.parse(AdaptorNative.catalogue_module(module_name))
          found.fetch("kinds").each { |kind| build_kind(namespace, kind) }
          namespace
        end

        private

        # The first use of the module of a kind loads its classes.
        def open(kind)
          name = MODULES[kind.split("/", 2).first]
          Model.const_get(name, false) if name
        end

        def plain(value)
          value.is_a?(Integer) || value == true || value == false ? value : value.to_s
        end

        # The conversion of a list. An item that does not fit stays text, such as ALL between networks.
        def list(items, words)
          item = case items
                 when "integer" then ->(text) { Integer(text, 10) }
                 when "address" then Address.method(:parse)
                 when "network" then Network.method(:parse)
                 else ->(text) { words.fetch(text, text) }
                 end
          lambda do |value|
            texts = value.is_a?(Array) ? value.map { |one| text(one) } : [text(value)] - ["", "none"]
            texts.map do |text|
              item.call(text)
            rescue ArgumentError
              text
            end.freeze
          end
        end

        def integer(value)
          value.is_a?(Integer) ? value : Integer(text(value), 10)
        end

        def check(id, value, type)
          raise TypeError, "#{id} takes #{type.name =~ /\A[AEIOU]/ ? 'an' : 'a'} #{type}, not #{value.inspect}" unless value.is_a?(type)

          value
        end

        def boolean(id, value)
          raise TypeError, "#{id} takes true or false, not #{value.inspect}" unless [true, false].include?(value)

          value
        end

        def word(id, words, value, closed = true)
          return words.key(value) if value.is_a?(Symbol) && words.value?(value)
          return value if value.is_a?(String) && (words.key?(value) || !closed)

          raise ArgumentError, "#{id} takes one of #{words.values.map(&:inspect).join(', ')}, not #{value.inspect}"
        end

        # The name of an object. An object must have a kind that the field can name.
        def linked(id, to, value)
          if value.is_a?(KindObject) || value.is_a?(Key)
            kind = value.kind
            raise TypeError, "#{id} takes #{to.join(' or ')}, not #{kind}" unless to.empty? || to.include?(kind)
          end
          name_of(value)
        end

        def build_kind(namespace, kind)
          id = kind.fetch("kind").freeze
          name = kind.fetch("class")
          manage = kind.fetch("access") == "manage"
          read = Class.new(KindObject)
          read.const_set(:KIND, id)
          read.const_set(:ACCESS, kind.fetch("access").freeze)
          read.include(BASES[id]) if BASES.key?(id)
          edit = Class.new(KindEdit)
          edit.const_set(:KIND, id)
          tables = {}
          states = Class.new(ObjectLinks)
          kind.fetch("fields").each do |field|
            words = field.fetch("words").zip(field.fetch("word_names").map { |word| word.downcase.to_sym }).to_h.freeze
            add_reader(read, field, words)
            tables[field.fetch("name").to_sym] = words.invert.freeze unless words.empty?
            add_link(states, field)
            add_writer(edit, field, words) if manage && field.fetch("editable")
          end
          read.const_set(:WORDS, tables.freeze)
          unless states.instance_methods(false).empty?
            namespace.const_set(kind.fetch("links_class"), states)
            read.__send__(:define_method, :links) { states.new(self) }
          end
          @classes[id] = namespace.const_set(name, read)
          @edits[id] = namespace.const_set("#{name}Edit", edit) if manage
        end

        def add_reader(type, field, words)
          name = field.fetch("name")
          id = field.fetch("id").freeze
          through = field["through"]&.freeze
          filter = field["filter"]&.freeze
          part = field["part"] && field["part"].fetch("kind").freeze
          body = case field.fetch("shape")
                 when "link" then -> { Kinds.target(self, id, nil) }
                 when "link-or-word" then -> { Kinds.target(self, id, words) }
                 when "links" then -> { Links.new(view, ref, id, nil, filter) }
                 when "attachments" then -> { Links.new(view, ref, id, through) }
                 when "parts" then -> { Kinds.parts(self, id, part) }
                 when "block" then -> { Kinds.blocks(self, id, part).first }
                 when "block-list" then -> { Kinds.blocks(self, id, part) }
                 when "block-map" then -> { Kinds.blocks(self, id, part).to_h { |block| [block.name, block] }.freeze }
                 when "monitors" then -> { Kinds.monitors(self, id) }
                 else
                   convert = reader(field, words)
                   -> { Kinds.read(self, id, convert) }
                 end
          type.__send__(:define_method, name, &body)
          return unless %w[flag switch].include?(field.fetch("shape"))

          type.__send__(:define_method, "#{name}?") { __send__(name) == true }
        end

        def add_link(states, field)
          id = field.fetch("id").freeze
          filter = field["filter"]&.freeze
          part = field["part"] && field["part"].fetch("kind").freeze
          body = case field.fetch("shape")
                 when "link", "link-or-word" then -> { Kinds.link(@object, id) }
                 when "links" then -> { Kinds.links(@object.view, @object.ref, id, nil, filter) }
                 when "attachments" then -> { Kinds.parts(@object, id, part) }
                 else return
                 end
          states.__send__(:define_method, field.fetch("name"), &body)
        end

        def add_writer(type, field, words)
          name = field.fetch("name")
          id = field.fetch("id").freeze
          if field["part"]
            return unless field["part"].fetch("access") == "manage"

            part = field["part"].fetch("kind").freeze
            type.__send__(:define_method, name) { _parts(id, part) }
            return
          end
          write = writer(field, words)
          type.__send__(:define_method, "#{name}=") { |value| _set(id, write, value) }
          type.__send__(:define_method, field.fetch("clear")) { _clear(id) }
        end
      end
    end
  end
end

require_relative "catalogue"
