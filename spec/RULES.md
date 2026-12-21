# Rules

- Preserve SQLite schema and runtime data layout compatibility with the Python original.
- Preserve callback token format/HMAC/TTL semantics and plain-vs-signed callback separation.
- Preserve user-visible HTML templates, callback payloads and i18n keys.
- Do not log tokens, credentials or signing keys.
