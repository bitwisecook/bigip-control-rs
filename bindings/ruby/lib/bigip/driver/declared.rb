# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # One object of an application. The kind is a REST kind, for example "tm:ltm:pool". The
  # properties are a Hash with the name of the object, or its path below the application, and its other REST
  # properties. A field for a secret, for example the password, has a token such as
  # <tt>{ secret: "name" }</tt> and not a value.
  class DeclaredResource
    attr_reader :kind, :properties, :settings

    # The settings can have fromData and serviceDiscovery.
    def initialize(kind, properties, settings: {})
      reserved = settings.keys.map(&:to_s) & %w[kind properties]
      raise ArgumentError, "#{reserved.first.inspect} is not a setting" unless reserved.empty?

      @kind = kind.dup.freeze
      @properties = properties.dup.freeze
      @settings = settings.dup.freeze
      freeze
    end

    def to_h
      settings.merge(kind: kind, properties: properties)
    end
  end

  # All the objects of one application of the BIG-IP 21.1 Declarative API.
  class Declaration
    attr_reader :application, :resources, :settings

    # The application is a path such as "/Common/shop". The settings have the other fields
    # that the Declarative API accepts for an application.
    def initialize(application, resources, settings: {})
      root, @partition, @name, extra = application.to_s.split("/", -1)
      unless root == "" && extra.nil? && [@partition, @name].none? { |part| part.nil? || part.empty? }
        raise ArgumentError, "#{application.inspect} is not an application path such as /Common/shop"
      end

      reserved = settings.keys.map(&:to_s) & %w[name partition resources]
      raise ArgumentError, "#{reserved.first.inspect} is not a setting" unless reserved.empty?

      @application = application.to_s.dup.freeze
      @resources = resources.dup.freeze
      @settings = settings.dup.freeze
      freeze
    end

    # Plans a creation (no previous Declaration), a replacement, or a deletion (no desired
    # Declaration) and returns a DeclaredPlan. Opens no connection. The previous one must be
    # the declaration that made the application. The two must have the same application and
    # settings. Raises DeclarationError if they do not make a plan.
    def self.plan(previous: nil, desired: nil)
      fields = Protocol.invoke("declared_plan", { previous: previous&.to_h, desired: desired&.to_h })
      DeclaredPlan.new(fields, previous, desired)
    end

    # Compares this with a response for its application that you saved, and returns a
    # ComparedApplication. The response is a Hash. Opens no connection.
    def compare(response)
      ComparedApplication.new(Protocol.invoke("declared_compare", { declaration: to_h, response: response }))
    end

    def to_h
      settings.merge(name: @name, partition: @partition, resources: resources.map(&:to_h))
    end
  end

  # The kind and the name of an object in an application.
  DeclaredMember = Struct.new(:kind, :name) do
    def self.from_projection(fields)
      new(fields.fetch("kind"), fields.fetch("name")).freeze
    end

    def to_s
      "#{kind} #{name}"
    end
  end

  # What a plan does to one object. The action is :add, :update, :remove or :keep. The
  # properties are the names of the ones that an update changes.
  class DeclaredChange
    attr_reader :resource, :action, :properties

    def initialize(fields)
      @resource = DeclaredMember.from_projection(fields)
      @action = fields.fetch("action").to_sym
      @properties = fields.fetch("properties").freeze
      freeze
    end
  end

  # The difference between two declarations of one application. It does not prove that a
  # device will accept the desired declaration. Declaration.plan makes a plan. For the
  # plan that goes back, exchange the two declarations.
  class DeclaredPlan
    attr_reader :application, :previous, :desired
    # The request: :create, :replace, :delete, or :unchanged, which sends no request.
    attr_reader :action
    # A DeclaredChange for each desired object in its order, and then for each object to
    # remove.
    attr_reader :changes

    def initialize(fields, previous, desired)
      @application = fields.fetch("application").freeze
      @action = fields.fetch("action").to_sym
      @changes = fields.fetch("changes").map { |row| DeclaredChange.new(row) }.freeze
      @previous = previous
      @desired = desired
      freeze
    end

    # Runs the plan on a device in memory, with the requests and checks of a real one, and
    # returns an AppliedDeclaration. Opens no connection. The device has the current
    # Declaration, or the previous one of the plan. It accepts every declaration, so this
    # does not prove that a BIG-IP device does the same. With the fault :refuse the device
    # refuses the change. With :lose_response it makes the change and its response is lost.
    # Raises DeclaredApplyError if the rehearsal fails.
    def rehearse(current: nil, fault: nil)
      AppliedDeclaration.new(Protocol.invoke("declared_rehearse", { previous: previous&.to_h, desired: desired&.to_h,
                                                                  current: current&.to_h, fault: fault }))
    end
  end

  # The paths of the applications, and the device that reported them.
  class DeclaredApplications
    attr_reader :device, :applications

    def initialize(fields)
      @device = DeviceIdentity.new(fields.fetch("device"))
      @applications = fields.fetch("applications").freeze
      freeze
    end
  end

  # An object that the device reports. Its properties include defaults and read-only
  # fields.
  class ObservedResource
    attr_reader :kind, :path, :properties

    def initialize(fields)
      @kind, @path, @properties = fields.values_at("kind", "path", "properties").each(&:freeze)
      freeze
    end
  end

  # An application as the device reports it now. This is not the declaration that made it.
  # It shows a later change to an object, and can include objects that the device made. It is
  # incomplete if the device could not list the objects, and the driver read only the
  # declared objects.
  class ObservedApplication
    attr_reader :application, :resources, :settings

    def initialize(fields)
      @application = fields.fetch("application").freeze
      @resources = fields.fetch("resources").map { |row| ObservedResource.new(row) }.freeze
      @settings = fields.fetch("settings").freeze
      @incomplete = fields.fetch("incomplete")
      freeze
    end

    def incomplete?
      @incomplete
    end
  end

  # One application and the device that reported it. The application is nil if it does not
  # exist.
  class DeclaredApplicationRead
    attr_reader :device, :application

    def initialize(fields)
      @device = DeviceIdentity.new(fields.fetch("device"))
      @application = ObservedApplication.new(fields["application"]) if fields["application"]
      freeze
    end
  end

  # A declared property that a read did not confirm. The doubt is :not_reported,
  # :different, :additional if the read also has other entries, or :kept if the replacement
  # omits the property and the read still has the previous value. The device ignores a
  # property that it does not know, and then does not report it.
  class DeclaredUnconfirmed
    attr_reader :resource, :property, :doubt

    def initialize(fields)
      @resource = DeclaredMember.from_projection(fields)
      @property = fields.fetch("property").freeze
      @doubt = fields.fetch("doubt").to_sym
      freeze
    end
  end

  # The difference between a declaration and what the device reports.
  class DeclaredComparison
    # Declared objects that the device does not report.
    attr_reader :missing
    # Reported objects that are not in the declaration. The device makes some objects
    # itself, for example a node for a pool member.
    attr_reader :unexpected
    # Declared properties that the read did not confirm.
    attr_reader :unconfirmed

    def initialize(fields)
      @missing, @unexpected = fields.values_at("missing", "unexpected").map do |rows|
        rows.map { |row| DeclaredMember.from_projection(row) }.freeze
      end
      @unconfirmed = fields.fetch("unconfirmed").map { |row| DeclaredUnconfirmed.new(row) }.freeze
      @incomplete = fields.fetch("incomplete")
      freeze
    end

    # True if the device could not list the objects. Then +unexpected+ is empty, but other
    # objects can exist.
    def incomplete?
      @incomplete
    end

    # True if the read confirmed all the declaration, and the device listed no other object.
    def confirmed?
      !incomplete? && [missing, unexpected, unconfirmed].all?(&:empty?)
    end
  end

  # Why a plan cannot run now. The reason is :unqualified, :exists, :absent,
  # :missing_partition, :missing_resource, :secret or :other_writers. With :secret, an
  # object uses a secret, and the driver cannot get its value. With :other_writers, the
  # caller did not set only_writer. The partition and the resource are
  # nil if the reason does not refer to one.
  class DeclaredBlocker
    attr_reader :reason, :message, :partition, :resource

    def initialize(fields)
      @reason = fields.fetch("reason").to_sym
      @message = fields.fetch("message").freeze
      @partition = fields["partition"]&.freeze
      @resource = DeclaredMember.from_projection(fields["resource"]) if fields["resource"]
      freeze
    end

    def to_s
      message
    end
  end

  # What prevents a plan on a device. The comparison is between the previous declaration
  # and the current application. It is nil if there is no previous declaration or the
  # application does not exist.
  class DeclaredCheck
    attr_reader :device, :blockers, :comparison

    def initialize(fields)
      @device = DeviceIdentity.new(fields.fetch("device"))
      @ready = fields.fetch("ready")
      @blockers = fields.fetch("blockers").map { |row| DeclaredBlocker.new(row) }.freeze
      @comparison = DeclaredComparison.new(fields["comparison"]) if fields["comparison"]
      freeze
    end

    # True if nothing prevents the plan.
    def ready?
      @ready
    end
  end

  # A change that the device accepted. The comparison is between the desired declaration
  # and the application after the request. It is nil after a deletion. The device accepts a
  # property that it does not know, so look at the unconfirmed properties before you depend
  # on a value.
  class AppliedDeclaration
    attr_reader :device, :application, :action, :comparison

    def initialize(fields)
      @device = DeviceIdentity.new(fields.fetch("device"))
      @application = fields.fetch("application").freeze
      @action = fields.fetch("action").to_sym
      @comparison = DeclaredComparison.new(fields["comparison"]) if fields["comparison"]
      freeze
    end
  end

  # An application from a saved response, and its difference from a declaration.
  class ComparedApplication
    attr_reader :application, :comparison

    def initialize(fields)
      @application = ObservedApplication.new(fields.fetch("application"))
      @comparison = DeclaredComparison.new(fields.fetch("comparison"))
      freeze
    end
  end

  # A declaration or a plan that is not valid. The reason is :path, :kind, :response_kind,
  # :properties, :name, :read_only, :partition, :secret, :duplicate, :setting,
  # :no_declaration, :applications, :settings or :no_resources. The fields are a Hash of
  # strings that the reason refers to, for example "kind", "name" and "property". They never
  # have the value of a secret.
  class DeclarationError < BindingError
    attr_reader :reason, :fields

    def initialize(code, message, reason, fields, record = nil)
      @reason = reason.to_sym
      @fields = fields.freeze
      super(code, message, record)
    end
  end

  # A change that did not run, or with a result that is not known.
  class DeclaredApplyError < BindingError
    # :blocked if something prevented the plan, :refused if the device refused the change and
    # a read shows the same application, :uncertain if the application possibly changed, or
    # :not_sent if the connection or a read failed before the change.
    attr_reader :outcome
    # How far the request came: "not-sent", "maybe-delivered" or "answered".
    attr_reader :delivery
    # The path of the application. It is nil for :not_sent.
    attr_reader :application
    # A DeclaredBlocker for each reason that prevents the plan.
    attr_reader :blockers
    # The ObservedApplication after an :uncertain change. It is nil if the application does
    # not exist or the read failed.
    attr_reader :observed

    def initialize(code, message, fields, record = nil)
      @outcome = fields.fetch("outcome").to_sym
      @delivery = fields.fetch("delivery")
      @application = fields["application"]
      @blockers = fields.fetch("blockers", []).map { |row| DeclaredBlocker.new(row) }.freeze
      @observed = ObservedApplication.new(fields["observed"]) if fields["observed"]
      super(code, message, record)
    end
  end

  module DeclaredFailure # :nodoc:
    def self.error(error)
      message, detail = error.values_at("message", "detail")
      code = error.fetch("code")
      return DeclaredApplyError.new(code, message, detail, error) if detail.key?("outcome")

      DeclarationError.new(code, message, detail.fetch("reason"), detail.reject { |key, _| key == "reason" }, error)
    end
  end
  private_constant :DeclaredFailure
end
