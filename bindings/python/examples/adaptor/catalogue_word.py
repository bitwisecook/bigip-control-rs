# SPDX-License-Identifier: MIT

"""Classify a recorded value with a generated Python string enum."""

from argparse import ArgumentParser
from importlib import import_module


def classify(word_type, raw_value):
    value = word_type(raw_value)
    return value.value, value.is_known


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("symbol", help="qualified enum type in the model or document package")
    parser.add_argument("value", nargs="+", help="recorded string value")
    args = parser.parse_args()
    module, _, name = args.symbol.rpartition(".")
    if not module.startswith(("bigip_control.model.", "bigip_control.document.")):
        parser.error("choose a generated enum in the model or document package")
    word_type = getattr(import_module(module), name)
    for raw_value in args.value:
        text, known = classify(word_type, raw_value)
        kind = "known" if known else "unknown"
        print(f"{text}: {kind}")


if __name__ == "__main__":
    main()
