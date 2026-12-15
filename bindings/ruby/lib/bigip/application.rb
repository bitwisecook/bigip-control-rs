# SPDX-License-Identifier: MIT

module BigIP
  # The desired topology, revisions, ingress listeners and rollout strategy.
  Release = Struct.new(:topology, :blue_revision, :green_revision, :ingress, :rollout, keyword_init: true) do
    # Open a saved release manifest without connecting to an appliance.
    def self.load(path)
      new(**JSON.parse(File.read(path, encoding: "UTF-8"), symbolize_names: true))
    end
  end

  # One candidate object and its traffic weight. 10,000 basis points is 100 percent.
  WeightedTarget = Struct.new(:target, :basis_points, keyword_init: true) do
    # Decode the allocation entry as a native identity and integer weight.
    def self.from_projection(fields)
      new(target: ObjectIdentity.from_projection(fields.fetch("target")), basis_points: fields.fetch("basis_points"))
    end
  end

  # The traffic allocation at one ingress before and after a stage.
  TrafficAllocation = Struct.new(:ingress, :before, :after, keyword_init: true) do
    # Decode the listener and before and after weights.
    def self.from_projection(fields)
      new(ingress: ObjectIdentity.from_projection(fields.fetch("ingress")),
          before: fields.fetch("before").map { |target| WeightedTarget.from_projection(target) },
          after: fields.fetch("after").map { |target| WeightedTarget.from_projection(target) })
    end
  end

  # The stage number, estate changes and new traffic weights by site.
  ReleaseStage = Struct.new(:number, :promotion, :estate_revision, :steps, :allocations, keyword_init: true) do
    def promotion?
      promotion
    end

    # Decode the dependency-ordered changes and allocations for one stage.
    def self.from_projection(fields)
      new(number: fields.fetch("stage"), promotion: fields.fetch("promotion"),
          estate_revision: fields.fetch("estate_revision"),
          steps: fields.fetch("steps").map { |step| PlanStep.from_projection(step) },
          allocations: fields.fetch("allocations").transform_values { |allocation| TrafficAllocation.from_projection(allocation) })
    end
  end

  # An offline plan ordered from the first stage to promotion.
  ReleasePlan = Struct.new(:application, :blue_revision, :green_revision, :stages, keyword_init: true) do
    # Decode the ordered release plan without exposing the protocol envelope.
    def self.from_projection(fields)
      new(application: fields.fetch("application"), blue_revision: fields.fetch("blue_revision"),
          green_revision: fields.fetch("green_revision"),
          stages: fields.fetch("stages").map { |stage| ReleaseStage.from_projection(stage) })
    end
  end
end
