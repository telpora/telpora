# Security Policy

## Reporting a Vulnerability

Please **do not** open public GitHub issues for security vulnerabilities.

Send vulnerability reports privately to **security@telpora.com** with:

- A clear description of the issue and affected component (`protocol`, `edge`, `server`, `cli`, `desktop`, or `inspector`).
- Minimal reproduction steps or proof-of-concept.
- Any suggested remediation or impact assessment.

## Response Commitments

- Initial acknowledgment within **48 hours**.
- Triage and remediation timeline within **5 business days**.
- Coordinated disclosure after a fix is released, with reporter credit if requested.

## Security Design Invariants

- API tokens are accepted strictly via `Authorization: Bearer <token>` headers and never via query strings.
- Self-hosted tokens use the dedicated `tlp_srv_` prefix, stored exclusively as keyed cryptographic hashes (`HMAC-SHA256`).
- Local MCP tooling restricts exposure to `127.0.0.1` / `localhost`, blocks sensitive local service ports by default, and requires out-of-band human confirmation for allowlist changes.
