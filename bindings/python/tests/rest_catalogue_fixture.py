# SPDX-License-Identifier: MIT

import sys

from f5orchestrator.rest import request_target


for line in sys.stdin:
    template, *parameters = line.rstrip("\n").split("\t")
    print(request_target(template, *parameters))
