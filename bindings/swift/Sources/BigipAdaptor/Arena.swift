// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipTransport
import CBigip

/// The C forms of the values of the adaptor.
extension Arena {
    package func data(_ value: Value?) -> bigip_data {
        var data = bigip_data()
        guard let value else {
            data.type = bigip_data_type(BIGIP_DATA_NONE)
            return data
        }
        switch value {
        case .text(let s):
            data.type = bigip_data_type(BIGIP_DATA_TEXT)
            data.text = cString(s)
        case .integer(let i):
            data.type = bigip_data_type(BIGIP_DATA_INTEGER)
            data.integer = i
        case .flag(let b):
            data.type = bigip_data_type(BIGIP_DATA_FLAG)
            data.flag = b
        case .address(let s):
            data.type = bigip_data_type(BIGIP_DATA_ADDRESS)
            data.text = cString(s)
        case .endpoint(let s):
            data.type = bigip_data_type(BIGIP_DATA_ENDPOINT)
            data.text = cString(s)
        case .list(let items):
            data.type = bigip_data_type(BIGIP_DATA_LIST)
            data.items = buffer(items.map { self.data($0) })
            data.count = items.count
        }
        return data
    }

    package func fields(_ fields: [String: Desired]) -> [bigip_field_value] {
        fields.keys.sorted().map { name in
            var field = bigip_field_value()
            field.name = cString(name)
            switch fields[name]! {
            case .value(let v): field.value = data(v)
            case .null: field.value = data(nil)
            case .pending(let source): field.pending = cString(source)
            }
            return field
        }
    }
}
