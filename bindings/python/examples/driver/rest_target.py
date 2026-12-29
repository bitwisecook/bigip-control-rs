# SPDX-License-Identifier: MIT

"""Make the target of an iControl REST request for a pool member.

The program prints the target. It does not connect to a device.

    python rest_target.py /Common/app/pool
"""

import sys

from bigip_control.driver.rest import request_target


def main():
    pool = sys.argv[1] if len(sys.argv) > 1 else "/Common/app/pool"
    # The library writes each slash of a full path as a tilde, and escapes the query.
    # The member has an IPv6 address in route domain 7, and port 443.
    print(request_target(
        "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}",
        pool, "/Common/2001:db8::1%7.443",
        query={"name": "a & b", "$select": "fullPath,generation"},
    ))


if __name__ == "__main__":
    main()
