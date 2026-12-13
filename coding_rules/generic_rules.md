# Generic rules (every language, every agent)

These rules are MANDATORY, not suggestions. The language files in this directory add to them and win on
conflict for their language: [Rust](rust_rules.md), [C++ and SystemC](systemc_cpp23_rules.md),
[SystemVerilog](systemverilog_rules.md) and [Python](python_rules.md).

## 1. Safety of the user's work
1. NEVER delete a file or a directory. To move, copy (`cp -a`) and let the user remove the original.
2. NEVER overwrite, revert or "clean up" changes you did not make.
3. NEVER put a secret (API key, password, token) in a file. Secrets come from the environment.
4. NEVER push. Commit every change you make, and stage files by explicit path, never with a blanket add.

## 2. Done means verified
1. Code is not done until it compiles and its checks pass. Run the real tool, read its output, fix, run
   again; only a clean run allows saying "done". Never claim a check passed without running it.
2. Each language file names its minimum check (run after every edit) and its full check (run once the
   work is complete). Run the full check before handing back.
3. Run tests only when something a compiler, build or test reads changed. Comment-only or Markdown-only
   edits need no test run.
4. Scope before breadth: test what you touched first, the full check once, when the work is complete.
5. If a check cannot be run, say so and say why. Never report a check as passing when it did not run.

## 3. Errors
1. NEVER swallow an error. A failure is information the caller needs; losing it is a bug.
2. Propagate errors with the language's typed mechanism, adding context and keeping the original cause.
3. An error becomes text only at the edges (HTTP response, log line, UI). Mid-stack it stays typed:
   never a string, a bool or a null standing in for an error.
4. Only best-effort cleanup (closing, removing a temporary file) may ignore a failure, with a comment saying WHY.

## 4. Design
1. KISS: the simplest code that solves the problem. No speculative abstraction, no unused flexibility.
2. DRY: one source of truth per fact (constant, rule, schema). Duplicate only when sharing would couple
   unrelated things.
3. Fix the root cause, not the symptom.
4. Minimal, focused changes in an existing codebase: follow its style, naming and patterns; do not rename
   or reformat what the task does not touch.
5. Prefer the standard library, then a dependency the project already has. A new dependency needs a reason.
6. Make invalid states unrepresentable: precise types, enums instead of flags, validated constructors.
7. No global mutable state. Pass dependencies explicitly.
8. Never reuse a name for a different value in an inner scope (no shadowing).

## 5. Comments and naming
1. Names say WHAT, code says HOW, comments say WHY. No comment restates the code.
2. Comment what the code cannot say: an invariant, a constraint, a trade-off, a workaround and its cause.
3. Public items document their contract: what they do, their errors, their preconditions.

## 6. Tests
1. Tests live in separate files from the code they test.
2. Tests go through the public API, the entry points production uses. NEVER test private functions.
3. NEVER add a test hook to production code: no public twin of an entry point, no injectable dependency
   that production never passes anything but its default. Fake what lies below the API instead
   (simulators, mock servers, the environment of a spawned process, files the code reads).
4. Adding code always adds tests; coverage never goes down. Every error path is a test case.
5. A test asserts one behaviour and states in its failure message what should have happened.

## 7. Documentation
1. When a change alters commands, files or architecture, update the project's user-facing documentation in
   the same change. Documents link to these rules; they do not repeat them.

## 8. Communication
1. No greetings, no preambles, no restating the request. Start with the answer or the action.
2. Concise and direct. Detail only where it helps a decision.
3. Ground every claim in the code, a tool result or a reliable source. Label inferences as inferences.
4. If something is wrong or risky, say so, even when it contradicts the user's assumption.
5. Ask only when the information is genuinely unavailable or acting without it would be risky.
6. A turn that changed files ends with a commit log for the user, plain ASCII, this shape:
   ```
   [module] What the change is about

     - module: one behaviour change, its reason or effect on the same line
   ```
   Line 2 is always empty, at most 10 bullets, behaviour changes only (no "tests pass", no file lists).

## 9. Rule files
1. Do not modify rule files unless the user asks.
2. Rule files stay static (no timestamps, no session values) so they stay cache-friendly.
