# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require_relative "../adaptor/adaptor"
require_relative "catalogue"

module BigIP
  # The generated classes of the model.
  #
  # <tt>bigip-control-generate ruby</tt> writes one file for each module of the catalogue, such as
  # <tt>bigip/model/ltm</tt>, with the module BigIP::Model::Ltm. Each kind has a class that reads an
  # Observation of a View, and each kind that the library can manage also has an edit class that
  # changes it through a Transaction:
  #
  #   require "bigip"
  #   require "bigip/model/ltm"
  #
  #   pool = BigIP::Model::Ltm::Pool.new(view.get(device.key("ltm/pool", "/Common/web")))
  #   pool.load_balancing_mode                  # a String, or nil when it is not set
  #
  #   edit = BigIP::Model::Ltm::PoolEdit.new(tx, pool.key)
  #   edit.description = "checkout"
  #   edit.members["/Common/web1:80"].ratio = 5
  #   edit.clear_description
  #
  # A field gives nil when it is not set or is null. A field that the load did not read raises
  # NotLoadedError, so an absent value never looks empty. Each field is a real method, and each
  # object is frozen: there is no method_missing and no dynamic attribute. The first require of a
  # module builds its classes from the compiled catalogue of the native module, and
  # sig/bigip/model has their signatures.
  module Model
    # An object of one kind, read from an Observation of a View.
    class KindObject
      # The kind, such as "ltm/pool".
      KIND = ""
      # "manage", "read" or "refer".
      ACCESS = "refer"

      # The Key of the object of this kind at the path. No I/O.
      def self.key_of(device, path)
        device.key(self::KIND, path)
      end

      # Each object of this kind in the View, as a Hash from its full path.
      def self.all_in(view)
        view.each_with_object({}) do |observation, found|
          found[observation.key.name] = new(observation) if observation.key.kind == self::KIND
        end
      end

      # Reads an Observation of the kind of the class. Raises TypeError for another kind.
      def initialize(observation)
        raise TypeError, "#{self.class} reads an Observation of a View" unless observation.is_a?(Observation)
        unless observation.key.kind == self.class::KIND
          raise TypeError, "#{self.class} reads #{self.class::KIND}, not #{observation.key.kind}"
        end

        @observation = observation
        freeze
      end

      # The Observation that the object reads.
      attr_reader :observation

      # The Key.
      def key
        @observation.key
      end

      # The full path, such as "/Common/web".
      def name
        @observation.key.name
      end

      # The Field of a catalogue name, such as "default-pool". A Field that the source did not give
      # has the state :unread.
      def field_state(field)
        @observation.field(field) || Kinds.unread(field)
      end

      def ==(other)
        other.class == self.class && other.key == key
      end
      alias eql? ==

      def hash
        [self.class, key].hash
      end

      def inspect
        "#<#{self.class} #{name}>"
      end
    end

    # The changes to one object, held in a Transaction.
    class KindEdit
      # The kind, such as "ltm/pool".
      KIND = ""

      # Edits the object of a Key, of the kind of the class.
      def initialize(tx, key, path = [])
        raise TypeError, "expected a BigIP::Key, not #{key.class}" unless key.is_a?(Key)
        if path.empty? && key.kind != self.class::KIND
          raise TypeError, "#{self.class} edits #{self.class::KIND}, not #{key.kind}"
        end

        @tx = tx
        @key = key
        @path = path.dup.freeze
        freeze
      end

      # The Key of the object.
      attr_reader :key

      def inspect
        "#<#{self.class} #{key.name}>"
      end

      private

      # The names of these methods start with "_": no field has such a name.

      def _set_field(id, to, value)
        raise ArgumentError, "nil cannot set #{id}: call the clear_ method of the field" if value.nil?

        @tx.set(@key, @path + [id], Kinds.plain(value, id, to))
      end

      def _clear_field(id)
        @tx.clear(@key, @path + [id])
        self
      end

      def _part(id, name, part)
        Kinds.class_of(part, "Edit").new(@tx, @key, @path + [id, name.to_s])
      end
    end

    # The parts of an edited object, such as the members of a pool, by name.
    class PartsEdit
      def initialize(owner, id, part)
        @owner = owner
        @id = id
        @part = part
        freeze
      end

      # The edit of one part.
      def [](name)
        @owner.__send__(:_part, @id, name, @part)
      end

      def inspect
        "#<#{self.class} #{@owner.key.name} #{@id}>"
      end
    end

    # Builds the classes of each module. The generated files call it.
    module Kinds # :nodoc:
      TRUE = %w[true yes enabled enable].freeze

      def self.text(field)
        value = field.value
        value.is_a?(Array) ? value.join(" ") : value.to_s
      end

      def self.integer(field)
        case field.type
        when :integer then field.value
        when :flag then field.value ? 1 : 0
        else Integer(text(field), 10)
        end
      end

      def self.flag(field)
        field.type == :flag ? field.value : TRUE.include?(text(field).downcase)
      end

      def self.names(field)
        return field.value.map(&:to_s).freeze if field.value.is_a?(Array)

        found = text(field)
        (found.empty? || found == "none" ? [] : [found]).freeze
      end

      # The conversion of each form that is not text.
      READ = {
        "integer" => method(:integer), "flag" => method(:flag), "links" => method(:names),
        "list" => method(:names)
      }.freeze

      # The Field of a name that the source did not give.
      def self.unread(name)
        Field.__send__(:new, name.to_s.freeze, :unread, nil, nil)
      end

      def self.not_loaded(kind, field, why)
        ErrorRecord.build({ "kind" => "error", "class" => "invalid", "code" => "bigip.view.not-loaded",
                            "message" => "#{kind} #{field}: #{why}; load it with device.load",
                            "retry" => "refresh", "delivery" => "not-sent", "retryable" => false }, nil)
      end

      def self.read(object, id, convert)
        field = object.observation.field(id)
        state = field.nil? ? :unread : field.state
        case state
        when :known then convert.call(field)
        when :null, :unset then nil
        when :unread then raise not_loaded(object.class::KIND, id, "the load did not read it")
        else raise not_loaded(object.class::KIND, id, "its value is opaque")
        end
      end

      def self.parts(object, part)
        type = class_of(part)
        object.observation.parts.each_with_object({}) do |(name, observation), found|
          found[name] = type.new(observation) if observation.key.kind == type::KIND
        end.freeze
      end

      # The value that a transaction takes. An object must have a kind that the field can name.
      def self.plain(value, id, to)
        case value
        when KindObject, Key
          kind = (value.is_a?(Key) ? value : value.key).kind
          raise TypeError, "#{id} takes #{to.join(' or ')}, not #{kind}" unless to.empty? || to.include?(kind)

          value.name
        when Array then value.map { |item| plain(item, id, to) }
        when String, Numeric, true, false then value
        else value.to_s
        end
      end

      # The class of a part kind, which can be in another module.
      def self.class_of(part, suffix = "")
        require_relative MODULES.fetch(part["module"])
        Model.const_get(part["module_name"], false).const_get("#{part['class']}#{suffix}", false)
      end

      # Builds the classes of one module of the catalogue into a namespace.
      def self.build(namespace, module_name)
        AdaptorNative.load_native
        found = JSON.parse(AdaptorNative.catalogue_module(module_name))
        found.fetch("kinds").each { |kind| build_kind(namespace, kind) }
        namespace
      end

      def self.build_kind(namespace, kind)
        read = Class.new(KindObject)
        read.const_set(:KIND, kind.fetch("kind").freeze)
        read.const_set(:ACCESS, kind.fetch("access").freeze)
        edit = Class.new(KindEdit)
        edit.const_set(:KIND, kind.fetch("kind").freeze)
        kind.fetch("fields").each { |field| add_field(read, edit, field) }
        namespace.const_set(kind.fetch("class"), read)
        namespace.const_set("#{kind.fetch('class')}Edit", edit) if kind.fetch("access") == "manage"
      end

      def self.add_field(read, edit, field)
        name = field.fetch("name")
        id = field.fetch("id").freeze
        part = field["part"]
        if field.fetch("form") == "parts"
          part = AdaptorNative.deep_freeze(part)
          read.__send__(:define_method, name) { Kinds.parts(self, part) }
          if field.fetch("editable") && part.fetch("access") == "manage"
            edit.__send__(:define_method, name) { PartsEdit.new(self, id, part) }
          end
          return
        end
        convert = READ.fetch(field.fetch("form"), method(:text))
        read.__send__(:define_method, name) { Kinds.read(self, id, convert) }
        return unless field.fetch("editable")

        to = AdaptorNative.deep_freeze(field.fetch("to"))
        edit.__send__(:define_method, "#{name}=") { |value| _set_field(id, to, value) }
        edit.__send__(:define_method, field.fetch("clear")) { _clear_field(id) }
      end
      private_class_method :build_kind, :add_field
    end
  end
end
