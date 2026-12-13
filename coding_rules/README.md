# Coding rules

Rules for humans and coding agents working on C++ and SystemC, Rust, Python and SystemVerilog code.
They are written to be copied into any project, so the files name no repository paths or commands.

Written by Juan Manuel CABA <contact@juan.email>, and licensed under the Apache License 2.0.
Keep this attribution when you copy or change the files.

## Files

- [generic_rules.md](generic_rules.md): rules for every language. Read it first.
- [systemc_cpp23_rules.md](systemc_cpp23_rules.md): C++23 and SystemC, header-only design and `constexpr` first.
- [rust_rules.md](rust_rules.md): Rust.
- [python_rules.md](python_rules.md): Python.
- [systemverilog_rules.md](systemverilog_rules.md): SystemVerilog.

## Using them in a project

1. Copy the directory into the project.
2. Point your agent or contributors at `generic_rules.md`, and at the language file for the code they touch.
3. Add the project's own commands and configuration files to the rule files where a rule refers to
   "the project's" check or settings. The rules describe what must happen, not how your tools are named.

A language file adds to `generic_rules.md` and wins over it for that language.
