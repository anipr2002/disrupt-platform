#!/bin/sh
# Stands in for Codex on the agents engine (DISRUPT_CODEX): an app server signed in with
# an API key, which refuses to read rate limits as Codex 0.172 does, and lists two models
# when asked which it offers.
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) echo '{"id":1,"result":{"userAgent":"codex/0.172.0"}}' ;;
    *'"method":"model/list"'*)
      echo '{"id":2,"result":{"data":[{"id":"gpt-sol","model":"gpt-sol","displayName":"GPT-Sol","description":"Fast, go-to model","hidden":false,"isDefault":true},{"id":"gpt-old","model":"gpt-old","displayName":"GPT-Old","hidden":true,"isDefault":false}]}}' ;;
    *'"method":"account/rateLimits/read"'*)
      echo '{"id":2,"error":{"code":-32600,"message":"chatgpt authentication required to read rate limits"}}' ;;
  esac
done
