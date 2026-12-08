#!/bin/sh
# Stands in for Claude Code on the agents engine (DISRUPT_CLAUDE), so the Agents page's
# usage limits are tested without anyone's sign-in: it answers `initialize` and then
# `get_usage` over the stream-json control protocol, as `claude -p` does, on a Max plan
# with 42% of its session and 58% of its week used.
#
# It is the assistant too: started with Disrupt's tools as an in-process MCP server, it
# answers anything said by thinking a moment, calling `machine` and then `read` through
# them, and answering in Markdown with a table; told to "Turn", it asks `control` to turn
# `motor1` and says whether it could; told to "Wait", it answers nothing until it is
# interrupted; asked about "Topics", it looks at the source through `source` and says
# whether one is open. Asked about a slice of a recording with `/steady` in it, it says back
# that topic's line. Asked which models it offers, it lists Opus (its default) and Haiku, and
# it writes each model it is told to change to into $DISRUPT_FAKE_CLAUDE_MODELS, if set.
now=$(date +%s)
iso() { date -u -r "$1" +%Y-%m-%dT%H:%M:%SZ 2>/dev/null || date -u -d "@$1" +%Y-%m-%dT%H:%M:%SZ; }
session=$(iso $((now + 2 * 3600 + 11 * 60)))
week=$(iso $((now + 27 * 3600 + 30 * 60)))
text() {
  printf '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"%s"}}}\n' "$1"
}
while IFS= read -r line; do
  case "$line" in
    *'"request_id":"models"'*)
      echo '{"type":"control_response","response":{"subtype":"success","request_id":"models","response":{"models":[{"value":"default","resolvedModel":"claude-opus-5-5","displayName":"Default (recommended)"},{"value":"opus","resolvedModel":"claude-opus-5-5","displayName":"Opus 5.5","description":"For complex work and everyday tasks"},{"value":"haiku","resolvedModel":"claude-haiku-5-5","displayName":"Haiku 5.5","description":"Fastest for quick answers"}]}}}' ;;
    *'"request_id":"disrupt-1"'*)
      echo '{"type":"control_response","response":{"subtype":"success","request_id":"disrupt-1","response":{}}}' ;;
    *'"subtype":"set_model"'*)
      model=$(printf '%s' "$line" | sed 's/.*"model":"\([^"]*\)".*/\1/')
      [ -n "$DISRUPT_FAKE_CLAUDE_MODELS" ] && echo "$model" >> "$DISRUPT_FAKE_CLAUDE_MODELS"
      id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
      echo "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"$id\",\"response\":{}}}" ;;
    *'"type":"user"'*'<slice '*'/steady'*)
      # Asked about a slice of the timeline's recording: says back what it was told of
      # /steady, so a test sees the counts the engine gave for exactly that stretch.
      said=$(printf '%s' "$line" | grep -o '`/steady` ([^)]*): [^\\]*' | head -n 1)
      text "Told: $said"
      echo '{"type":"result","subtype":"success","is_error":false,"result":"told"}' ;;
    *'"type":"user"'*'"content":"Wait'*) ;;
    *'"type":"user"'*'"content":"Turn'*)
      echo '{"type":"control_request","request_id":"tool-2","request":{"subtype":"mcp_message","server_name":"disrupt","message":{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"control","arguments":{"component":"motor1","command":{"do":"motor_go_for","rpm":600,"revolutions":1}}}}}}' ;;
    *'"request_id":"tool-2"'*)
      text "I asked to turn \`motor1\`."
      echo '{"type":"result","subtype":"success","is_error":false,"result":"I asked to turn motor1."}' ;;
    *'"type":"user"'*'"content":"Topics'*)
      echo '{"type":"control_request","request_id":"tool-4","request":{"subtype":"mcp_message","server_name":"disrupt","message":{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"source","arguments":{}}}}}' ;;
    *'"request_id":"tool-4"'*'"state":"idle"'*)
      text "No source is open."
      echo '{"type":"result","subtype":"success","is_error":false,"result":"none"}' ;;
    *'"request_id":"tool-4"'*)
      text "The source could not be seen."
      echo '{"type":"result","subtype":"success","is_error":false,"result":"unseen"}' ;;
    *'"type":"user"'*)
      echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Look at the machine first, then read a signal."}}}'
      echo '{"type":"control_request","request_id":"tool-1","request":{"subtype":"mcp_message","server_name":"disrupt","message":{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"machine","arguments":{}}}}}' ;;
    *'"request_id":"tool-1"'*)
      echo '{"type":"control_request","request_id":"tool-3","request":{"subtype":"mcp_message","server_name":"disrupt","message":{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"read","arguments":{"signals":["synthetic/0"],"points":24}}}}}' ;;
    *'"request_id":"tool-3"'*)
      text "I looked at the machine "
      text "through \`machine\`: **two parts**.\n\n"
      text "| Part | Kind |\n|---|---|\n"
      text "| \`encoder1\` | encoder |\n| \`motor1\` | motor |"
      echo '{"type":"result","subtype":"success","is_error":false,"result":"done"}' ;;
    *'"subtype":"interrupt"'*)
      echo '{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["interrupted"]}' ;;
    *'"request_id":"init"'*)
      echo '{"type":"control_response","response":{"subtype":"success","request_id":"init","response":{}}}' ;;
    *'"request_id":"usage"'*)
      printf '{"type":"control_response","response":{"subtype":"success","request_id":"usage","response":{"subscription_type":"max","rate_limits_available":true,"rate_limits":{"five_hour":{"utilization":42,"resets_at":"%s"},"seven_day":{"utilization":58,"resets_at":"%s"},"model_scoped":[{"display_name":"Fable","utilization":0,"resets_at":"%s"}]}}}}\n' "$session" "$week" "$week" ;;
  esac
done
