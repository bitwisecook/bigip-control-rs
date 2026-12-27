# SPDX-License-Identifier: MIT

module BigIP
  # The key of an object: its authority, its kind in catalogue form, such as
  # "ltm/pool", and its name. The partition is the first folder of the name.
  ObjectIdentity = Struct.new(:authority, :kind, :name, keyword_init: true) do
    # Builds the value from the Hash of a result.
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

    # Builds the value from the Hash of a result. The action and the reason are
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

  # One read that failed while preparing an estate preview. The object identifies
  # its authority. The code, classification and delivery come from the reader.
  EstateReadDiagnostic = Struct.new(:object, :code, :message, :classification, :delivery, keyword_init: true)

  # The planned steps in dependency order and the reads that could not supply evidence.
  EstatePreview = Struct.new(:steps, :diagnostics, keyword_init: true)

  # Preview an estate through one primary REST, tmsh or archive driver per
  # named authority. See the {connected estate guide}[link:../bindings/ruby/docs/getting-started.html#preview-an-estate-from-authority-readers].
  module Estate
    # Reads the selected authorities and returns an EstatePreview. A failed
    # or missing reader leaves its objects blocked. Differing or absent objects
    # require ownership or absence evidence from checked execution.
    # This read admits no run.
    # +timeout:+ limits the wait in seconds. A read can still finish after
    # the caller's wait ends.
    def self.preview(manifest, drivers:, providers: nil, timeout: nil)
      raise TypeError, "the estate manifest is a Hash" unless manifest.is_a?(Hash)
      raise TypeError, "the estate drivers are a Hash by authority" unless drivers.is_a?(Hash)

      entries = DriverSpec.entries(drivers) { |driver| DriverSpec.estate_reader(driver) }
      result = Protocol.invoke("estate_preview_drivers", { manifest: manifest },
                               drivers: entries, providers: providers, timeout: timeout)
      steps = result.fetch("steps").map { |step| PlanStep.from_projection(step) }
      diagnostics = result.fetch("diagnostics").map do |diagnostic|
        EstateReadDiagnostic.new(
          object: ObjectIdentity.from_projection(diagnostic.fetch("id")),
          code: diagnostic.fetch("code"), message: diagnostic.fetch("message"),
          classification: diagnostic.fetch("class").to_sym, delivery: diagnostic.fetch("delivery").to_sym
        )
      end
      EstatePreview.new(steps: steps, diagnostics: diagnostics)
    end
  end

  # Runs estate transactions on the observations in a JSON file. Opens no connection. With
  # reject_publication, the fixture refuses the publication and the transaction rolls back. The
  # agents are a Hash from each authority to the SecretMap of its agent. With them, the fixture
  # refuses a secret that its agent does not supply. Without them, it accepts each secret.
  class EstateFixture
    # Returns the secrets that the agent of each authority must supply, as a Hash from the
    # authority to an Array of SecretToken. The manifest is a Hash.
    def self.secrets(manifest)
      Protocol.invoke("estate_secrets", { manifest: manifest }).transform_values do |tokens|
        tokens.map { |token| SecretToken.from_projection(token) }
      end
    end

    def initialize(path, reject_publication: false, agents: nil)
      @document = JSON.parse(File.read(path, encoding: "UTF-8"))
      @document["reject"] = @document.fetch("manifest").fetch("publication") if reject_publication
      @document["agents"] = agents if agents
    end

    # Returns the secrets that the agent of each authority must supply. See
    # EstateFixture.secrets.
    def secrets
      self.class.secrets(@document.fetch("manifest"))
    end

    # Returns the planned changes in dependency order.
    def preview
      steps = Protocol.invoke("estate_preview", { manifest: @document.fetch("manifest"),
                                               observed: @document.fetch("observed", []) })
      steps.map { |step| PlanStep.from_projection(step) }
    end

    # Examines the changes and their inverses. Changes nothing.
    def check
      fields = Protocol.invoke("estate_check_fixture", @document)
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
      fields = Protocol.invoke(operation, @document)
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
