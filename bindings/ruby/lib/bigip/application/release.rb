# SPDX-License-Identifier: MIT

module BigIP
  # The desired topology, revisions, ingress listeners and rollout strategy.
  class Release < Struct.new(:topology, :blue_revision, :green_revision, :ingress, :rollout, keyword_init: true)
    # Loads a release manifest from a JSON file.
    def self.load(path)
      new(**JSON.parse(File.read(path, encoding: "UTF-8"), symbolize_names: true))
    end

    # Plans the stages and returns a ReleasePlan. Opens no connection.
    def plan
      ReleasePlan.from_projection(Protocol.invoke("application_plan", to_h))
    end
  end

  # A target and its traffic weight. 10,000 basis points are 100 percent of the traffic.
  WeightedTarget = Struct.new(:target, :basis_points, keyword_init: true) do
    # Builds the value from the Hash of a result.
    def self.from_projection(fields)
      new(target: ObjectIdentity.from_projection(fields.fetch("target")), basis_points: fields.fetch("basis_points"))
    end
  end

  # The traffic allocation at one ingress before and after a stage.
  TrafficAllocation = Struct.new(:ingress, :before, :after, keyword_init: true) do
    # Builds the value from the Hash of a result.
    def self.from_projection(fields)
      new(ingress: ObjectIdentity.from_projection(fields.fetch("ingress")),
          before: fields.fetch("before").map { |target| WeightedTarget.from_projection(target) },
          after: fields.fetch("after").map { |target| WeightedTarget.from_projection(target) })
    end
  end

  # One stage of a plan. The keys of allocations are the site names.
  ReleaseStage = Struct.new(:number, :promotion, :estate_revision, :steps, :allocations, keyword_init: true) do
    def promotion?
      promotion
    end

    # Builds the value from the Hash of a result.
    def self.from_projection(fields)
      new(number: fields.fetch("stage"), promotion: fields.fetch("promotion"),
          estate_revision: fields.fetch("estate_revision"),
          steps: fields.fetch("steps").map { |step| PlanStep.from_projection(step) },
          allocations: fields.fetch("allocations").transform_values { |allocation| TrafficAllocation.from_projection(allocation) })
    end
  end

  # The planned stages of a release, in order.
  ReleasePlan = Struct.new(:application, :blue_revision, :green_revision, :stages, keyword_init: true) do
    # Builds the value from the Hash of a result.
    def self.from_projection(fields)
      new(application: fields.fetch("application"), blue_revision: fields.fetch("blue_revision"),
          green_revision: fields.fetch("green_revision"),
          stages: fields.fetch("stages").map { |stage| ReleaseStage.from_projection(stage) })
    end
  end
end
