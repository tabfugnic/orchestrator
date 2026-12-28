# Write for the reader

Use plain language for all project-authored text people read. This includes
documentation, code comments, agent instructions, generated text, issue and
PR descriptions, CLI help, logs and error messages. Apply this rule when
adding or changing text. Check generated output as readers will see it.

Our writing standard uses [ISO 24495-1:2023, Plain language — Part 1:
Governing principles and guidelines](https://www.iso.org/standard/78907.html).
We used the [public account of the four principles](https://www.iplfederation.org/advancing-standards).
We did not have access to the full standard and make no claim of ISO conformity.

## Write and review in context

Authors and reviewers must identify who will read the text, what they know
and need, what they want to accomplish and where they will encounter it.
Check all four principles before handing off a change or recommending approval.

- **Relevant.** Give readers the facts they need to act or decide. In a code
  comment, explain why a constraint matters. In a PR, describe the effect on
  users and the evidence that the change works.
- **Findable.** Put the key information where readers look first. Use task
  headings and numbered steps in guides. Group CLI options by purpose and
  put searchable identifiers near the start of log messages.
- **Understandable.** Use familiar words and consistent names. Keep necessary
  technical terms and explain them when readers may need help. Preserve exact
  conditions, limits and distinctions even when a shorter sentence is possible.
- **Usable.** Give a clear next step and a way to tell whether it worked.
  Tell operators how to recover from errors. Give agents explicit conditions
  for stopping or seeking human review.

Preserve machine-readable contracts and compatibility requirements, including
flags, field names, exit codes and any message text that tools depend on.
Automate only reliably measurable checks, such as whether a documented flag
exists. Readability scores alone cannot establish plain language.

## Examples and reader checks

**Setup guide for a new operator**

*Before*

“Configure the appropriate identifier prior to execution.”

*After*

> **Choose the Linear team**
>
> 1. In Linear, use **Copy model UUID** on the team you want the worker to monitor.
> 2. Set `LINEAR_TEAM_ID` to that UUID. Before starting the worker, review
>    the team's **Todo** list. Every issue there is eligible, across all projects.

Give a new operator the guide and ask them to prepare a worker for one team
without starting it. Can they find the heading, explain which issues qualify
and set the variable to the team's UUID instead of a project's UUID?

**Log message for an operator investigating a failed run**

*Before*

“Processing interrupted. Manual intervention required.”

*After*

“PLAID-42 worker stopped after claiming the issue. Check In Progress
in Linear and look for an existing PR before moving the issue back to Todo.”

Mix the sample into logs for several issues. Ask the operator to locate
PLAID-42, explain how far the worker got and show what they would check
before retrying. If they miss the PR check, revise the message and try again.

## Keep the orchestrator in Rust

Write orchestrator code, tests and supporting tools in Rust. Prefer the
standard library and existing dependencies. Get human approval before
adding a dependency or introducing another language. Managed repositories
may run their own checks in any language. Keep shell fixtures limited to
testing how the worker runs a managed repository's verification script.
