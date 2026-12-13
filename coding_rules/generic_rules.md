# Generic rules

These rules apply to every language and every agent. The language rule files in this directory add
to them. On a conflict, the language file wins for its language.

## 1. Safety of the user's work
1. Never delete a file or a directory. To move one, copy it and leave the original for the user to remove.
2. Never overwrite, revert or "clean up" changes you did not make.
3. Never write a secret (API key, password, token) into a file. Read secrets from the environment.

## 2. Done means verified
1. Code is not done until it builds and its checks pass. Run the check, read its output, fix, and run it
   again. Say "done" only after a clean run.
2. Never claim a check passed unless you ran it. If a check cannot run, say so and say why.
3. Run the checks for what changed. A change that no compiler, build or test reads (a comment, a document)
   needs no test run.
4. Test the touched code first. Run the full gate once, when the work is complete.
5. Each language rule file names its minimum check and its full check.

## 3. Errors
1. Never swallow an error. A failure is information the caller needs; losing it is a bug.
2. Propagate errors with the language's typed mechanism. Add context and keep the original cause.
3. Turn an error into text only at the edges: an HTTP response, a log line, a terminal message. Inside
   the program it stays typed. Never use a string, a boolean or a null in place of an error.
4. Only best-effort cleanup (closing a handle, removing a temporary file) may ignore a failure. Say why in a comment.

## 4. Design
1. KISS: the simplest code that solves the problem. No speculative abstraction and no unused flexibility.
2. DRY: one source of truth for each fact (constant, rule, schema). Duplicate only when sharing would couple unrelated things.
3. Fix the root cause, not the symptom.
4. Make minimal, focused changes in an existing codebase. Follow its style, names and patterns. Do not
   rename or reformat what the task does not touch.
5. Prefer the standard library, then a dependency the project already has. A new dependency needs a reason.
6. Make invalid states unrepresentable: precise types, enumerations instead of flags, validated constructors.
7. No global mutable state. Pass dependencies explicitly.
8. Never reuse a name for a different value in an inner scope. No shadowing.

## 5. Comments and naming
1. Names say WHAT, code says HOW, comments say WHY. No comment restates the code.
2. Comment what the code cannot say: an invariant, a constraint, a trade-off, a workaround and its cause.
3. Public items state their contract: what they do, their errors and their preconditions.

## 6. Tests
1. Keep tests in files separate from the code they test.
2. Test through the public API, the same entry points production uses. Never test private functions.
3. Never add a test hook to production code: no public twin of an entry point, no injected dependency that
   production never changes. Fake what lies below the API instead: simulators, mock servers, the
   environment of a spawned process, files the code reads.
4. Adding code adds tests. Coverage never goes down. Every error path is a test case.
5. A test asserts one behaviour. Its failure message says what should have happened.

## 7. Documentation
1. When a change alters commands, files or architecture, update the README and the affected documentation
   in the same change.
2. Documents link to the rules. They do not repeat them.

## 8. Version control
1. Commit completed work with explicit paths. Never `git add -A` or `git add .`. Check the status first,
   and leave out files that are not part of the change.
2. Never push, create a branch or amend a commit unless the user asks.
3. The commit message has this shape. Line 2 is always empty. Use at most 10 bullets, and list behaviour
   changes only (no "tests pass" and no file lists):
   ```
   [module] What the change is about

     - module: one behaviour change, with its reason or effect on the same line
   ```

## 9. Communication
1. No greetings, no preambles and no restating of the request. Start with the answer or the action.
2. Be concise and direct. Give detail only where it helps a decision.
3. Ground every claim in the code, a tool result or a reliable source. Label inferences as inferences.
4. If something is wrong or risky, say so, even when it contradicts the user's assumption.
5. Ask only when the information is unavailable or acting without it would be risky.

## 10. Rule files
1. Do not modify rule files unless the user asks.
2. Keep rule files static: no dates and no session values, so they stay cache-friendly.
