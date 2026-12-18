# SPDX-License-Identifier: MIT

module BigIP
  # The identity of an object in one authority.
  # The key of an object: its authority, its kind in catalogue form, such as
  # "ltm/pool", and its name. The partition is the first folder of the name.
  ObjectIdentity = Struct.new(:authority, :kind, :name, keyword_init: true) do
    # The names of the kinds before they were in catalogue form. They go in the
    # next minor version.
    RETIRED_OBJECT_KINDS = {
      virtual: "ltm/virtual", pool: "ltm/pool", rule: "ltm/rule", monitor: "ltm/monitor/tcp",
      dns_pool: "gtm/pool/*", wide_ip: "gtm/wideip/*"
    }.freeze

    def initialize(authority:, kind:, name:)
      text = RETIRED_OBJECT_KINDS[kind.is_a?(Symbol) ? kind : nil]
      if text
        warn("BigIP: the kind #{kind.inspect} is deprecated: use #{text.inspect}", uplevel: 1)
        kind = text
      end
      super(authority: authority, kind: kind.to_s, name: name)
    end

    # Builds the value from the hash of a bridge result.
    def self.from_projection(fields)
      new(authority: fields.fetch("authority"), kind: fields.fetch("kind"), name: fields.fetch("name"))
    end

    # The full object path, or nil if the name is not a full path.
    def path
      ObjectPath.new(name)
    rescue ArgumentError
      nil
    end

    # The first folder of the name, or nil if the name is not a full path.
    def partition
      path&.partition
    end
  end

  # A planned change of one object, with the objects that it depends on.
  PlanStep = Struct.new(:id, :requires, :activation, :action, :reason, keyword_init: true) do
    def activation?
      activation
    end

    # Builds the value from the hash of a bridge result. The action and the reason are
    # nil in the stages of a ReleasePlan.
    def self.from_projection(fields)
      new(id: ObjectIdentity.from_projection(fields.fetch("id")),
          requires: fields.fetch("requires").map { |dependency| ObjectIdentity.from_projection(dependency) },
          activation: fields.fetch("activation"), action: fields["action"]&.to_sym, reason: fields["reason"])
    end
  end

  # An attempted write. It is a forward change, or a compensation if restoring is true.
  WriteReceipt = Struct.new(:object, :applied, :restoring, keyword_init: true) do
    def applied?
      applied
    end

    def restoring?
      restoring
    end
  end

  # An observation of one object. If restorable is true, the value is sufficient to
  # restore the object.
  EstateObservation = Struct.new(:object, :state, :revision, :owner, :value, :restorable, keyword_init: true)

  # A reason that blocks a deployment. The object is nil if the reason is not for one object.
  DeploymentBlocker = Struct.new(:object, :reason, keyword_init: true)

  # The result of a check of the changes and their inverses.
  DeploymentCheck = Struct.new(:ready, :blockers, keyword_init: true) do
    def ready?
      ready
    end
  end

  # The result of a transaction. pending lists the objects that the rollback did not restore.
  DeploymentOutcome = Struct.new(:mode, :failure, :writes, :pending, :observed, keyword_init: true)

  # Runs estate transactions on the observations in a JSON file. Opens no connection.
  class EstateFixture
    def initialize(client, path, reject_publication: false, agents: nil)
      @client = client
      @document = JSON.parse(File.read(path, encoding: "UTF-8"))
      @document["reject"] = @document.fetch("manifest").fetch("publication") if reject_publication
      @document["agents"] = agents if agents
    end

    # Returns the secrets that the agent of each authority must supply. See
    # Client#estate_secrets.
    def secrets
      @client.estate_secrets(@document.fetch("manifest"))
    end

    # Returns the planned changes in dependency order.
    def preview
      steps = @client.invoke("estate_preview", manifest: @document.fetch("manifest"),
                                               observed: @document.fetch("observed", []))
      steps.map { |step| PlanStep.from_projection(step) }
    end

    # Examines the changes and their inverses. Changes nothing.
    def check
      fields = @client.invoke("estate_check_fixture", @document)
      blockers = fields.fetch("blockers").map do |blocker|
        object = blocker["id"] && ObjectIdentity.from_projection(blocker["id"])
        DeploymentBlocker.new(object: object, reason: blocker.fetch("reason"))
      end
      DeploymentCheck.new(ready: fields.fetch("ready"), blockers: blockers)
    end

    # Runs the transaction and returns a DeploymentOutcome.
    def deploy
      result("estate_deploy_fixture")
    end

    # Runs the transaction and returns a DeploymentOutcome, as deploy does.
    def rehearse
      result("estate_rehearse")
    end

    private

    def result(operation)
      fields = @client.invoke(operation, @document)
      writes = fields.fetch("writes").map do |write|
        WriteReceipt.new(object: ObjectIdentity.from_projection(write.fetch("object")), applied: write.fetch("applied"),
                         restoring: write.fetch("restoring"))
      end
      observations = fields.fetch("observed").map do |entry|
        data = entry.fetch("observation")
        EstateObservation.new(
          object: ObjectIdentity.from_projection(entry.fetch("id")), state: data.fetch("state").to_sym,
          revision: data["revision"], owner: data["owner"], value: data["value"], restorable: data["restorable"]
        )
      end
      DeploymentOutcome.new(
        mode: fields.fetch("mode").to_sym, failure: fields["failure"], writes: writes,
        pending: fields.fetch("pending").map { |object| ObjectIdentity.from_projection(object) }, observed: observations
      )
    end
  end
end
