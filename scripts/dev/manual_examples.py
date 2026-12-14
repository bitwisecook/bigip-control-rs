# SPDX-License-Identifier: MIT

"""Entrypoints for generated, single-language manual examples."""

from textwrap import indent

REST_ENV = "Set BIGIP_HOST and BIGIP_USERNAME to the management host and account, and BIGIP_PASSWORD to its password."


def go_program(body, *, connection=False):
    imports = ["encoding/json", "log", "os"]
    if connection:
        imports.insert(0, "context")
    imports = "\n".join(f'\t"{item}"' for item in imports)
    return (
        'package main\n\nimport (\n' + imports + '\n\n'
        '\tbigip "github.com/bitwisecook/bigip-control-rs/wrapper/go"\n)\n\n'
        + ('func required(key string) string {\n'
           '\tvalue := os.Getenv(key)\n\tif value == "" {\n'
           '\t\tlog.Fatalf("set %s", key)\n\t}\n\treturn value\n}\n\n' if connection else '')
        + 'func main() {\n' + indent(body, '\t')
        + '\n\tif err := json.NewEncoder(os.Stdout).Encode(result); err != nil {\n'
          '\t\tlog.Fatal(err)\n\t}\n}\n'
    )


def go_read(call, *, ssh=False):
    known = ', KnownHosts: required("BIGIP_KNOWN_HOSTS")' if ssh else ''
    kind = "SSHDriver" if ssh else "RESTDriver"
    body = (
        'driver := bigip.ReadDriver{Kind: bigip.' + kind + ', Host: required("BIGIP_HOST"),\n'
        '\tUsername: required("BIGIP_USERNAME"), Password: required("BIGIP_PASSWORD")' + known + '}\n'
        'client := bigip.Client{}\n'
        'result, err := ' + call + '\n'
        'if err != nil {\n\tlog.Fatal(err)\n}'
    )
    return go_program(body, connection=True)


def tcl_read(body, *, ssh=False):
    kind = "TMSH" if ssh else "IControlRest"
    setup = 'dict set options known_hosts $::env(BIGIP_KNOWN_HOSTS)\n' if ssh else ''
    return (
        'package require bigip::binding 2.0\n\n'
        'set options [dict create host $::env(BIGIP_HOST) \\\n'
        '    username $::env(BIGIP_USERNAME) password $::env(BIGIP_PASSWORD)]\n'
        + setup + f'set driver [::bigip::{kind} new $options]\n'
        'set adaptor [::bigip::Adaptor new $driver]\n'
        'try {\n' + indent(body, '    ') +
        '\n} finally {\n    $adaptor destroy\n    $driver destroy\n}\n'
    )


def python_driver(*, ssh=False):
    options = 'os.environ["BIGIP_HOST"], os.environ["BIGIP_USERNAME"], os.environ["BIGIP_PASSWORD"]'
    if ssh:
        return f'drivers.TMSH(drivers.SSH({options}, known_hosts=os.environ["BIGIP_KNOWN_HOSTS"]))'
    return f'drivers.IControlRest({options})'
