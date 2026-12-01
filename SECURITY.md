# Security policy

Mimamori can end processes and includes a privileged helper (`mimamori-helper`) that runs through polkit. We take
security reports seriously.

## Reporting a vulnerability
**Please do not open a public issue.** Use GitHub's
[private vulnerability reporting](https://docs.github.com/en/code-security/security-advisories/guidance-on-reporting-and-writing-information-about-vulnerabilities/privately-reporting-a-security-vulnerability)
for this repository.

We aim to acknowledge reports within 7 days and to publish a fix and advisory within 90 days.

## Scope
These areas are especially relevant:
- `crates/helper`: argument validation and privilege handling
- the polkit policy (`data/*.policy`)
- process signalling (PID reuse, signalling the wrong process)
- the Flatpak host collector (`flatpak-spawn --host`)
- parsing of untrusted `/proc` content, such as process names and command lines

## Supported versions
Before 1.0, only the latest release receives security fixes.
