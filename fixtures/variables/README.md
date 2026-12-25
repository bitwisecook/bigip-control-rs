# Database variables with each type of value

A saved configuration with six variables that no BIG-IP has. `make_ucs.py` writes `backup.ucs` from `BigDB.dat`.

| Variable | Typed value | Typed default | Range |
| --- | --- | --- | --- |
| `lab.switch` | true | false | `disable` or `enable` |
| `lab.color` | `green` | `blue` | `blue` or `green` |
| `lab.count` | outside the range, `17` | -1 | -1 to 16 |
| `lab.large` | 7 | 18446744073709551615 | a whole number without limits |
| `lab.address` | `192.0.2.1%2` | no value | an address |
| `lab.password` | an error, because it is a secret | no value | text |
