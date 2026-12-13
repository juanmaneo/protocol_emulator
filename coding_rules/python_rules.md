# Python rules

These rules add to `generic_rules.md` and win over it for Python. The baseline is Python 3.11 or newer,
PEP 8 (style) and PEP 257 (docstrings). The project's linter, formatter and type checker enforce them,
and their configuration lives in the project's packaging metadata. Do not change that configuration without asking.

## 1. Done means verified
1. Minimum: `python3 -m py_compile file.py`. It checks syntax only; a misspelled name still passes.
2. Full, with every check clean before you say "done":
   - the formatter in check mode (layout),
   - the linter (PEP 8 naming and layout, PEP 257, bugs, security, simplifications),
   - the type checker in strict mode,
   - the tests.
3. Auto-fix and format tools may change the code. Read what changed, then run every check again.
4. Never silence a finding with `# noqa` or `# type: ignore` without the rule code and a comment saying WHY,
   for example `# noqa: S603  -- argv is a fixed list, no shell`.

## 2. PEP 8, enforced
1. Indent with 4 spaces, never tabs. Keep code lines within 79 characters and docstrings and comments within 72.
2. Leave two blank lines around top-level definitions and one around methods. Import one name per line,
   in three groups: standard library, third party, local.
3. Naming: `snake_case` for functions, variables and modules; `CapWords` for classes and exceptions (an
   exception name ends in `Error`); `UPPER_CASE` for module constants; a leading `_` for non-public names.
   Never name a variable `l`, `O` or `I`. Never name one after a builtin (`list`, `id`, `type`, `input`).
4. Use `is` or `is not` for `None`; `isinstance()` rather than comparing types; `startswith()` or
   `endswith()` rather than slicing; `def` rather than assigning a lambda to a name.

## 3. Types and data
1. Annotate every function signature. Use `Any` only at a boundary that is untyped (raw JSON), and convert
   the value to typed data there.
2. Use `@dataclass(frozen=True, slots=True)` or `NamedTuple` for records, and `Enum` for a closed set of
   values, rather than dictionaries with string keys or boolean flags.
3. Make arguments keyword-only (`*,`) for flags, and for any function with more than three parameters.
4. Never use a mutable default argument. Use `None` and create the value inside the function.
5. Never shadow a name: do not rebind it to a different meaning, reuse a loop variable after the loop, or
   reassign a parameter.

## 4. Errors
1. Never write a bare `except:`, and never `except Exception: pass`. Catch the narrowest exception that can occur.
2. Never swallow an exception. Handle it, or re-raise it with context: `raise ConfigError(...) from err`
   keeps the cause chain. Only best-effort cleanup may ignore one, with a comment saying WHY.
3. Give each package one exception hierarchy, with a subclass for each failure. Never return `None`,
   `False` or an error string in place of raising.
4. Keep only the line that can fail inside a `try` block. Put the rest in `else`.
5. Use `with` for every resource: files, locks, connections and temporary directories. Never call `open()` outside a `with`.
6. Use `assert` only in tests and for impossible states. `python -O` removes it, so it must never validate input.
7. Turn an error into text only at the edges: a command-line message or a log line.

## 5. Standard library first
1. Use `pathlib.Path` for paths, not string handling with `os.path`.
2. Use `subprocess.run([...], check=True)` with an argument list. Never use `shell=True` with a built string.
3. Use `logging` for diagnostics. Use `print` only for a command's real output.
4. Use `json`, `tomllib`, `argparse`, `itertools` and `functools` before adding a dependency.

## 6. Security
1. Never use `eval`, `exec`, `pickle` on untrusted data, or `yaml.load`. Use `yaml.safe_load`.
2. Read secrets from the environment. Never put them in source or logs.

## 7. Tests
1. Put tests in a test directory next to the code they test. Test through the public API, never a
   `_private` function.
2. Fake what lies below the API: temporary directories, a pseudo-terminal, the environment of a spawned
   process. Never add a test-only parameter to production code.
3. One behaviour per test. The assertion message says what should have happened.

## 8. Packaging and scripts
1. Keep project metadata, dependencies and tool settings in one packaging file.
2. Never `pip install` into the system Python. Use a virtual environment.
3. Put `if __name__ == "__main__":` at the end of a script. It calls a `main()` that returns an exit code.
4. Use plain `.py` files only: no notebooks and no IPython magics.
