# Fixtures

- `claude_get_usage.json`: what Claude Code 2.1.333 answered to `get_usage` on
  2026-12-01, signed in to a Team plan, with its `behaviors` (a summary of the
  person's own sessions) and most `null` fields left out.
- `codex_rate_limits.json`: an answer to `account/rateLimits/read` written by hand
  from the schema of Codex's app server (`V2GetAccountRateLimitsResponse`), since the
  Codex that took the Claude fixture was signed in with an API key, which has no
  limits. Replace it with a real answer from a ChatGPT sign-in when one is to hand.
