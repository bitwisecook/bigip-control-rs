# SPDX-License-Identifier: MIT

module BigIP
  # A configuration object scoped to one estate authority.
  ObjectIdentity = Struct.new(:authority, :partition, :kind, :name, keyword_init: true) do
    # Build an identity from the shared binding's object reference.
    def self.from_projection(fields)
      new(authority: fields.fetch("authority"), partition: fields.fetch("partition"),
          kind: fields.fetch("kind").to_sym, name: fields.fetch("name"))
    end

    # The qualified object path, or nil when the authority supplied only a name.
    def path
      path = ObjectPath.new(name)
      path if path.partition == partition
    rescue ArgumentError
      nil
    end
  end

  # A proposed object change and its prerequisite objects.
  PlanStep = Struct.new(:id, :requires, :activation, :action, :reason, keyword_init: true) do
    def activation?
      activation
    end

    # Decode a plan step, including action and reason when observations were supplied.
    def self.from_projection(fields)
      new(id: ObjectIdentity.from_projection(fields.fetch("id")),
          requires: fields.fetch("requires").map { |dependency| ObjectIdentity.from_projection(dependency) },
          activation: fields.fetch("activation"), action: fields["action"]&.to_sym, reason: fields["reason"])
    end
  end

  # A write attempt in application or compensation order.
  WriteReceipt = Struct.new(:object, :applied, :restoring, keyword_init: true) do
    def applied?
      applied
    end

    def restoring?
      restoring
    end
  end

  # A baseline or final observation on an estate object.
  EstateObservation = Struct.new(:object, :state, :revision, :owner, :value, :restorable, keyword_init: true)

  # A reason deployment preflight cannot proceed, optionally tied to an object.
  DeploymentBlocker = Struct.new(:object, :reason, keyword_init: true)

  # The outcome of checking the fixture's proposed forward and inverse changes.
  DeploymentCheck = Struct.new(:ready, :blockers, keyword_init: true) do
    def ready?
      ready
    end
  end

  # The terminal mode, receipts, pending objects and final observations.
  DeploymentOutcome = Struct.new(:mode, :failure, :writes, :pending, :observed, keyword_init: true)

  # Run an estate transaction against the baseline supplied in a local fixture.
  class EstateFixture
    def initialize(client, path, reject_publication: false)
      @client = client
      @document = JSON.parse(File.read(path, encoding: "UTF-8"))
      @document["reject"] = @document.fetch("manifest").fetch("publication") if reject_publication
    end

    # Preview the object changes in dependency order against the saved observations.
    def preview
      steps = @client.invoke("estate_preview", manifest: @document.fetch("manifest"),
                                               observed: @document.fetch("observed", []))
      steps.map { |step| PlanStep.from_projection(step) }
    end

    # Check whether the fixture has the observations needed for deployment.
    def check
      fields = @client.invoke("estate_check_fixture", @document)
      blockers = fields.fetch("blockers").map do |blocker|
        object = blocker["id"] && ObjectIdentity.from_projection(blocker["id"])
        DeploymentBlocker.new(object: object, reason: blocker.fetch("reason"))
      end
      DeploymentCheck.new(ready: fields.fetch("ready"), blockers: blockers)
    end

    # Deploy the fixture and return the resulting write and compensation receipts.
    def deploy
      result("estate_deploy_fixture")
    end

    # Rehearse the fixture transaction and return the recorded outcome.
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
