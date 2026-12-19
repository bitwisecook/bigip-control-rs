# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Makes the extension for BigIP::CustomRestDriver and the adaptor, BigIP::Adaptor.
# tools/ruby_binding.py runs this with the header and the static library of the C package.

require "mkmf"

include_folder = with_config("bigip-include") or abort "missing --with-bigip-include"
library = with_config("bigip-library") or abort "missing --with-bigip-library"
$INCFLAGS << " -I#{include_folder.quote}"
$CFLAGS << " -std=c11 -Wall -Wextra"
$LOCAL_LIBS << " #{library.quote} -lpthread -ldl -lm"
# callback.c uses POSIX threads, which -std=c11 hides on Linux.
$CFLAGS << " -D_GNU_SOURCE" unless RUBY_PLATFORM.include?("darwin")
# The library is static, so the extension keeps only the code that it uses.
$DLDFLAGS << if RUBY_PLATFORM.include?("darwin")
               " -Wl,-dead_strip -Wl,-exported_symbol,_Init_bigip_native"
             else
               " -Wl,--gc-sections -Wl,--exclude-libs,ALL"
             end
create_makefile("bigip_native")
