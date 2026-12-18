# Security policy

Kaos can run commands, edit files, call model providers, and persist agent state.
Review programs and tool permissions before running workflows from untrusted
sources. Keep API credentials and private session data out of issues and pull
requests.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting option on the repository's
Security tab if it is available. Otherwise, contact the maintainer through
[their GitHub profile](https://github.com/fmzbl) to arrange a private report.
Do not publish credentials, exploit details, or private user data in a public
issue while arranging disclosure.

Include the affected revision, platform, reproduction steps, impact, and a
minimal example with sensitive data removed. Reports are reviewed on a best
effort basis; there is no guaranteed response time.

## Supported revisions

Kaos is under active development. Security fixes target the current `main`
branch; older revisions have no separate maintenance commitment.
