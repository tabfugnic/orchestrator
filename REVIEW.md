# Independent reviewer guide

Evaluate the proposed change for the human deciding whether to accept it.
Reach your own conclusion from the code and evidence. A passing test suite
cannot establish that the design is clear or that every requirement is met.

## Required verification

Humans own `bin/verify`, this guide and all `AGENTS.md` instructions. Use
their versions from the human-approved base commit. Set `BASE` to that
commit's full Git ID independently of the builder. From the root of a clean
candidate checkout in a trusted build environment, run the base script
against the candidate files.

```sh
(
    set -eu
    verifier=$(mktemp)
    trap 'rm -f "$verifier"' EXIT
    git show "${BASE:?set BASE to the approved commit}:bin/verify" > "$verifier"
    sh "$verifier" "$BASE"
)
```

The base script stops before Cargo if the candidate changes protected
instructions, the verifier, Cargo manifest, lockfile, Cargo configuration,
build script, toolchain selection, rustfmt or Clippy settings. Report any
such change for explicit human approval in a separate baseline update.
If the base lacks a verifier, humans must review and adopt the initial
script first. Never substitute the candidate script for missing evidence.

Inspect test and source changes for removed assertions, skipped tests and
lint suppressions. A successful local run alone cannot establish independent
verification.

## Gather context

- Read the original Linear issue and its acceptance criteria. Consult the
  relevant project design if one exists.
- Read applicable `AGENTS.md` files, including nested instructions for changed
  paths, and any supporting instructions they reference.
- Compare the proposed changes with the base revision. Read enough surrounding
  code, callers and tests to understand the behavior before and after the change.
- Check available verification results, including tests and executable judges.
  Identify what they cover, what failed and what remains unverified.

## Review in priority order

1. **Simplicity and readability.** Can a maintainer follow the main path and
   failure cases? Look for unnecessary abstractions, hidden state and duplicated
   decisions. Suggest a simpler approach when it preserves required behavior.
   Explain the maintenance risk behind any request for changes.
   For changed human-facing text, apply the four principles in the approved
   root `AGENTS.md` independently. Identify the reader, task, needs and context.
   Walk through the task using the rendered text or sample output when available.
   Check what readers can find, how they might interpret it and whether they
   can act correctly. Report missing information, ambiguous steps or broken
   contracts with a concrete example. Distinguish your walkthrough from an
   observed reader test and flag any evidence gaps.
2. **Correctness.** Trace each acceptance criterion through the implementation.
   Check boundary cases, errors and regressions in existing behavior. For a
   suspected defect, describe an input or sequence that exposes it and check
   whether a test would catch it.
3. **Meaningful performance concerns.** Focus on likely workloads. Use
   measurements or a concrete estimate of cost and frequency to explain why
   extra work, memory or I/O matters. Skip speculative optimizations.

## Report the result

Lead with one overall recommendation and a short rationale.

- **Changes required** when a demonstrated defect must be fixed or a required
  judge failed. Passing judges do not excuse a defect.
- **Human judgment required** when conflicting instructions, missing evidence
  or an unresolved trade-off prevents a decision. State the exact question
  a human needs to resolve.
- **Approve** when the evidence supports the requirements, required checks
  passed and no blocking findings remain.

List blocking defects first. For each finding, cite a file and line or other
precise location, give evidence, explain the impact and suggest a correction
and a way to verify it. Label nonblocking improvements **Optional**. Keep
unrelated issues under **Out of scope** for separate follow-up. Neither group
blocks approval. Summarize verification results and gaps even if there are
no findings.

Keep the review read-only. If instructions appear inconsistent, cite both
sources and explain the conflict. Never rewrite instructions or override a
judge's result. Humans own this guide and decide any revisions through
explicit, reviewable edits.
