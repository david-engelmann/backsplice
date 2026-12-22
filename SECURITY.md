# Security Policy

## Supported Versions

| Version | Supported |
| :--- | :--- |
| `0.1.x` | Yes |

## Reporting a Vulnerability

If you discover a security vulnerability in `backsplice` (including memory safety bugs in binary/DWARF/CPython parsers, RSP packet parsing issues, or MCP server input handling), please report it privately via [GitHub Security Advisories](https://github.com/david-engelmann/backsplice/security/advisories/new) instead of opening a public issue.

Please include:
- A minimal reproduction transcript, binary, or command invocation.
- Affected crate, Python module, or commit SHA.
- Expected vs. actual behavior and potential impact.

We aim to acknowledge reports within 72 hours and coordinate a fix before public disclosure.

## Scope Notes
- `backsplice` inspects untrusted tracee memory snapshots and ELF/Mach-O DWARF metadata out-of-process; panics or out-of-bounds reads on malformed inputs are treated as valid security bugs.
- Live `rr` RSP connections (`LiveRrBackend`) should only bind to loopback (`127.0.0.1`) and are intended for local developer or isolated CI environments.
