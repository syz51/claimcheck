# Security policy

## Reporting a vulnerability

Report vulnerabilities privately through GitHub:
[open a security advisory](https://github.com/syz51/claimcheck/security/advisories/new).
Please do not open a public issue, pull request or discussion for them.

Include what an attacker can do, the affected command or input, the version or commit
(`claimcheck --version`), and minimal steps to reproduce. Leave out private documents or
secrets; synthetic examples are enough.

This is a one-maintainer project. Expect an acknowledgement within a week, and a fix or a
plan once the report is confirmed. You will be credited in the advisory unless you ask not
to be.

## Supported versions

Only the latest release, and `main`, get fixes while the project is pre-1.0.

## Scope

`claimcheck` reads local Markdown files, TOML configuration, JSONL reference registries, and
local source text files with no network access. Issues involving symlink traversal outside
expected paths, unbounded memory/CPU blowups on crafted inputs, or integrity-hash bypasses
(`source-text-changed`) are in scope.
