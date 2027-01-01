# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "adaptor_case"

class ClassificationTest < AdaptorCase
  KIND = "security/log/profile"

  def test_classification_survives_projection_and_view_release
    driver = rest_over do |request|
      assert_equal "GET", request.method
      body = case request.target.split("?", 2).first
             when "/mgmt/tm/sys/version"
               { entries: { version: { nestedStats: { entries: {
                 Version: { description: "21.1.0.1" }, Build: { description: "0.0.26" }
               } } } } }
             when "/mgmt/tm/cm/device"
               { items: [{ selfDevice: true, machineId: "lab" }] }
             when "/mgmt/tm/security/log/profile"
               { kind: "tm:security:log:profile:profilecollectionstate", totalItems: 3, items: [
                 { name: "system", partition: "Common", fullPath: "/Common/system", generation: 12, builtIn: "enabled" },
                 { name: "unread", partition: "Common", fullPath: "/Common/unread" },
                 { name: "user", partition: "Common", fullPath: "/Common/user", generation: 14, builtIn: "disabled" }
               ] }
             else
               flunk("unexpected request: #{request.target}")
             end
      [200, {}, JSON.generate(body)]
    end
    full = device_of(driver).load(KIND, whole: true).observations.map(&:classification)
    request = BigIP::InventoryRequest.new(authority: "east-a", kind: KIND, partition: "Common",
                                          fields: ["built-in"], page_size: 4, max_rows: 4)
    projected = driver.inventory_snapshot([request]).scan(KIND, fields: []).page(4).rows
    GC.start

    assert_equal full, projected.map(&:classification)
    assert projected.all? { |row| row.fields.empty? }
    evidence = projected.to_h { |row| [row.key.name, row.classification] }
    assert_equal [:system, "built-in", "rest", 12], evidence.fetch("/Common/system").to_a
    assert_equal [:user, "built-in", "rest", 14], evidence.fetch("/Common/user").to_a
    assert_equal [:unknown, nil, nil, nil], evidence.fetch("/Common/unread").to_a
    assert evidence.values.all?(&:frozen?)
  end
end
