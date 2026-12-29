# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"

module BigIP
  # What a device tells about Declarative Onboarding (DO), and what a document would do to it. A word
  # that this version knows is a Symbol, such as <tt>:may_remove</tt>.
  module Onboarding
    # A frozen Struct without setters.
    def self.record(*names, &body)
      Class.new(Struct.new(*names)) do
        names.each { |name| undef_method(:"#{name}=") }
        define_method(:initialize) do |*values|
          super(*values)
          freeze
        end
        class_eval(&body) if body
      end
    end
    private_class_method :record

    # The extension of a device, and the range of schema versions that it takes.
    Extension = record(:version, :schema_current, :schema_minimum)

    # What a device reports about one task. The +state+ is <tt>:running</tt>, <tt>:succeeded</tt>,
    # <tt>:failed</tt> or <tt>:unknown</tt>, which gives no evidence of a result. The +result_code+ can
    # differ from the HTTP status. A rollback can be incomplete. Codes and message IDs can be nil.
    Task = record(:id, :state, :result_code, :rolled_back, :message_id) do
      alias_method :rolled_back?, :rolled_back
    end

    # An entry of a document, with the names of its properties. The +name+ of the tenant itself is nil.
    Entry = record(:class_name, :name, :properties)

    # Why Declarative Onboarding did not read the device.
    Refusal = record(:code, :reasons)

    # A deployment can remove or create an object that the document does not name: <tt>:remove</tt>,
    # <tt>:may_remove</tt> or <tt>:create</tt>.
    ObjectEffect = record(:kind, :class_name, :name, :text) { define_method(:to_s) { text } }

    # A deployment removes or creates a number of SNMP communities: <tt>:remove_communities</tt> or
    # <tt>:create_communities</tt>. Their names are secrets.
    CommunityEffect = record(:kind, :count, :text) { define_method(:to_s) { text } }

    # The device and the document have different SNMP communities.
    CommunityDifference = record(:device, :document, :text) { define_method(:to_s) { text } }

    # A deployment changes the provisioning level of a module.
    ModuleEffect = record(:module_name, :from, :to, :text) { define_method(:to_s) { text } }

    # The scope of a deployment. It has names and no values.
    #
    # +requested+:: each Entry of the document
    # +previous+:: each Entry of the last deployment, empty if there was none, or nil if it is not known
    # +observed+:: each Entry that DO reads from the device, or a Refusal
    # +known_classes+:: the classes of the document and of the last one
    # +possible_restores+:: each Entry that only the last document has, or nil if they are not known
    # +side_effects+:: the changes outside the document, and +to_s+ of each one is a sentence
    # +side_effects_known+:: false if +side_effects+ has only the classes that the document names
    # +unknown_variables+:: database variables that the device does not have, which a deployment refuses
    # +wrong_variables+:: the reason for each database variable with a value that the device refuses
    Preview = record(:requested, :previous, :observed, :known_classes, :possible_restores, :side_effects,
                          :side_effects_known, :unknown_variables, :wrong_variables) do
      alias_method :side_effects_known?, :side_effects_known
    end

    # A native field that a document sets.
    #
    # +paths+:: the JSON pointers of the properties that set it, empty for an entry that only the device has
    # +key+:: the Key of the object, or nil if the document does not name it
    # +field+:: the name of the field, such as "mtu"
    # +effect+:: <tt>:same</tt>, <tt>:change</tt>, <tt>:create</tt>, <tt>:extra</tt> (only the device has
    #            the entry), <tt>:secret</tt> or <tt>:unclear</tt>
    # +reason+:: for <tt>:unclear</tt>: <tt>:no_name</tt>, <tt>:packed</tt>, <tt>:not_read</tt>,
    #            <tt>:no_type</tt>, <tt>:form</tt> or nil
    # +now+, +after+:: the Field on the device and in the document, or nil if there is none, and for a secret
    FieldChange = record(:paths, :key, :field, :effect, :reason, :now, :after)

    # A property that the library knows no native field for: its class and its JSON pointer.
    Unmapped = record(:class_name, :path)

    # What a document does to the native fields of a device: each FieldChange and each Unmapped.
    Changes = record(:fields, :unmapped)

    # Makes the objects from the reports of the library.
    module Reports # :nodoc:
      module_function

      def read(text)
        AdaptorNative.deep_freeze(JSON.parse(text))
      end

      def word(text)
        text&.tr("-", "_")&.to_sym
      end

      def extension(report)
        Extension.new(*report.fetch_values("version", "schema_current", "schema_minimum"))
      end

      def task(report)
        id, state, *rest = report.fetch_values("id", "state", "result_code", "rolled_back", "message_id")
        Task.new(id, word(state), *rest)
      end

      def entries(entries)
        entries.map { |one| Entry.new(one.fetch("class"), one["name"], one.fetch("properties")) }.freeze
      end

      def side_effect(effect)
        text = effect.fetch("text")
        case effect.fetch("kind")
        when "module" then ModuleEffect.new(effect.fetch("module"), effect.fetch("from"), effect.fetch("to"), text)
        when "other-communities" then CommunityDifference.new(effect.fetch("device"), effect.fetch("document"), text)
        when /communities\z/ then CommunityEffect.new(word(effect.fetch("kind")), effect.fetch("count"), text)
        else ObjectEffect.new(word(effect.fetch("kind")), effect.fetch("class"), effect.fetch("name"), text)
        end
      end

      def preview(report)
        previous, observed, restores = report.values_at("previous", "observed", "possible_restores")
        refused = observed.fetch("state") == "refused"
        Preview.new(
          entries(report.fetch("requested")),
          previous.fetch("state") == "unknown" ? nil : entries(previous.fetch("entries", [])),
          refused ? Refusal.new(*observed.fetch_values("code", "reasons")) : entries(observed.fetch("entries")),
          report.fetch("known_classes"),
          restores && entries(restores),
          report.fetch("side_effects").map { |effect| side_effect(effect) }.freeze,
          *report.fetch_values("side_effects_known", "unknown_variables", "wrong_variables")
        )
      end

      def key(report)
        kind, name, parent = report.values_at("kind", "name", "parent")
        parent ? key(parent).part(kind, name.to_s) : AdaptorNative.key(kind, name.to_s)
      end

      def change(change)
        now, after = change.values_at("now", "after").map { |field| field && Field.from_report(change["field"], field) }
        FieldChange.new(change.fetch("paths"), change["key"] && key(change["key"]), change.fetch("field"),
                        word(change.fetch("effect")), word(change["reason"]), now, after)
      end

      def changes(report)
        unmapped = report.fetch("unmapped").map { |one| Unmapped.new(one.fetch("class"), one.fetch("path")) }
        Changes.new(report.fetch("fields").map { |one| change(one) }.freeze, unmapped.freeze)
      end
    end
    private_constant :Reports

    def self.report(name, text) # :nodoc:
      Reports.public_send(name, Reports.read(text))
    end
    private_class_method :report
  end

  class Device
    # Reads the Onboarding::Extension of the device. Raises NotFoundError for a device without DO.
    def onboarding_extension(timeout: nil)
      onboarding_report(:extension, native_onboarding_extension(AdaptorNative.milliseconds(timeout)))
    end

    # Reads the scope of a deployment of a DO document, a Hash or its JSON text, as an
    # Onboarding::Preview. It changes nothing. DO also changes objects that the document does not name,
    # and the preview can miss some.
    def onboarding_preview(document, timeout: nil)
      onboarding_report(:preview, native_onboarding_preview(json_text(document), AdaptorNative.milliseconds(timeout)))
    end

    # Reads the objects that a DO document names, and gives each native field that the document sets
    # with the values of now and after, as Onboarding::Changes. It changes nothing.
    def onboarding_changes(document, timeout: nil)
      onboarding_report(:changes, native_onboarding_changes(json_text(document), AdaptorNative.milliseconds(timeout)))
    end

    # Reads one Onboarding::Task from its UUID. It starts no task.
    def onboarding_task(id, timeout: nil)
      onboarding_report(:task, native_onboarding_task(id, AdaptorNative.milliseconds(timeout)))
    end

    # Plans a DO deployment. The +reviewed+ document is a Hash or its JSON text. The +document+ is a
    # SecretToken with a version, which names the exact document to send. No I/O.
    def onboarding(reviewed, document, request_id: nil)
      native_onboarding_deployment(json_text(reviewed), document, request_id)
    end

    private

    def onboarding_report(name, text)
      Onboarding.__send__(:report, name, text)
    end
  end
end
