# Write in plain language

Use plain language for all engineering and product text. This includes
documentation, code comments, agent instructions, generated text, issue and
pull request descriptions, command-line help, logs, errors and anything else
people read.

- Use short, direct sentences and familiar words. Name who does what.
  Cut jargon, filler and vague claims. Use the same name for the same thing.
- Explain specialized terms and spell out unfamiliar acronyms on first use.
  Keep technical terms when they carry precise meaning.
- For errors, say what failed and what the reader can do next when known.
- Preserve exact names, flags, identifiers, data formats and text that tools
  rely on. Explain them in surrounding prose. Keep existing interfaces
  compatible.

## Examples

| Before | After |
| --- | --- |
| Initiate execution of a single polling cycle via `--once`. | Run the worker with `--once` to poll Linear once. |
| PR creation succeeded but Linear notification was unsuccessful. | The worker opened a pull request but could not post the link to Linear. |

## Before submitting or reviewing a change

Read the changed text and a sample of any output it generates. Can the
intended reader tell what happens and what to do next? Suggest specific
wording for unclear passages and check that edits preserve meaning and
compatibility. Keep unrelated cleanup separate.

Changes to governing instructions require explicit human review and approval.
