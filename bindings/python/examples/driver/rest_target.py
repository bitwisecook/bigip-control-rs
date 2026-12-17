# SPDX-License-Identifier: MIT

import sys

from bigip_control.driver.rest import request_target


def main():
    pool = sys.argv[1] if len(sys.argv) > 1 else "/Common/app/pool"
    print(request_target(
        "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}",
        pool, "/Common/2001:db8::1%7.443",
        query={"name": "a & b", "$select": "fullPath,generation"},
    ))


if __name__ == "__main__":
    main()
