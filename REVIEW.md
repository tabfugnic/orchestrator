# Independent reviewer guide

Evaluate the proposed change for the human deciding whether to accept it.
Reach your own conclusion from the code and evidence. A passing test suite
cannot establish that the design is clear or that every requirement is met.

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
