# Security

## Reporting

If you find a vulnerability in postrender, please report it privately to the maintainer instead of opening a public issue with exploit details.

## Current status

- Chain path traversal: **fixed** (`chain_id_ok` + path sentinel); covered by `chain_id_rejects_traversal`.
- Concurrent ingest lost updates / truncated JSONL: **fixed** (write lock + atomic replace); verified with 20 concurrent requests.
- Large/slow HTTP request: **mitigated** (15s read timeout, `POSTRENDER_MAX_REQUEST`, default 64MB).
- Context trust boundary: **open** — user/assistant text can be promoted into the system prompt. Do not feed untrusted web/tool content into `ingest_user` until provenance-aware trust levels are implemented.
- `renderCacheKey` uses a 32-bit hash; treat it as a cache key, not a security boundary.
- `/health` is unauthenticated and exposes only the version.

See `bench/flow-opt-20261223/report-security.md` for reproduction commands and details.
