# SPDX-License-Identifier: MIT

"""Inspect a template reference and table row in a local iApps service."""

from bigip_control.document import DeviceLink, iapps

SERVICE = {
    "name": "shop",
    "template": "/Common/example-http",
    "tables": [
        {
            "name": "members",
            "columnNames": ["addr"],
            "rows": [{"row": ["192.0.2.1"]}],
        }
    ],
}


def read_service():
    service = iapps.parse(SERVICE).root
    assert isinstance(service, iapps.Service)
    template = service.template
    assert isinstance(template, DeviceLink)
    assert template.kinds == ("sys/application/template",)
    assert service.tables
    table = service.tables[0]
    assert isinstance(table, iapps.Table) and table.rows
    row = table.rows[0]
    assert isinstance(row, iapps.Row)
    assert table.column_names == ("addr",) and row.row == ("192.0.2.1",)
    print(f"Template {template.path}, first member {row.row[0]}")


if __name__ == "__main__":
    read_service()
