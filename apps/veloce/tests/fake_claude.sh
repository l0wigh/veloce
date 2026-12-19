#!/usr/bin/env bash
# Fake `claude`, run through a symlink: starts the MCP server of its
# `--mcp-config`, asks two tools, waits for their results, then answers.
# What it receives is recorded next to the link.
dir=$(dirname "$0")
echo $$ >> "$dir/pids"
printf '%s\n' "$@" > "$dir/args.$$"
previous=
for argument; do
    [ "$previous" = --mcp-config ] && config=$argument
    previous=$argument
done
IFS= read -r input
printf '%s\n' "$input" > "$dir/stdin.$$"

event() { printf '{"type":"stream_event","event":%s}\n' "$1"; }
start() { event '{"type":"message_start","message":{"usage":{"input_tokens":10,"output_tokens":1}}}'; }
end() {
    event "{\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"$1\"},\"usage\":{\"output_tokens\":5}}"
    event '{"type":"message_stop"}'
}
result() {
    printf '{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","usage":{"input_tokens":%s,"output_tokens":%s}}\n' "$1" "$2"
}
text() {
    event "{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"$1\"}}"
    event '{"type":"content_block_stop","index":0}'
}

# A history with results: the conversation goes on in a new process.
if [[ $input == *veloce:tool_result* ]]; then
    start; text "from history"; end end_turn; result 10 5
    exit 0
fi

command=$(printf '%s' "$config" | sed -n 's/.*"command":"\([^"]*\)".*/\1/p')
socket=$(printf '%s' "$config" | sed -n 's/.*"--socket","\([^"]*\)".*/\1/p')
stat -c %a "$(dirname "$socket")" "$socket" > "$dir/modes.$$"
printf '%s' "$socket" > "$dir/socket.$$"
coproc BRIDGE { "$command" mcp-bridge --socket "$socket"; }
send() { printf '%s\n' "$1" >&"${BRIDGE[1]}"; }
receive() { IFS= read -r -u "${BRIDGE[0]}" answer && printf '%s\n' "$answer" >> "$dir/mcp.$$"; }

send '{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}'
receive
send '{"jsonrpc":"2.0","method":"notifications/initialized"}'
send '{"jsonrpc":"2.0","id":1,"method":"ping"}'
receive
send '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
receive
printf '{"type":"system","subtype":"init","mcp_servers":[{"name":"veloce","status":"connected"}]}\n'

start
# The tools it calls: `read` and `write`, or the two names of a file `names`.
first=read second=write
[ -f "$dir/names" ] && read -r first second < "$dir/names"
call=0
for arguments in '{"path":"a.txt"}' '{"path":"b.txt","content":"new"}'; do
    call=$((call + 1))
    name=$first
    [ $call = 2 ] && name=$second
    event "{\"type\":\"content_block_start\",\"index\":$call,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_$$_$call\",\"name\":\"mcp__veloce__$name\",\"input\":{}}}"
    event "{\"type\":\"content_block_delta\",\"index\":$call,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"${arguments//\"/\\\"}\"}}"
    event "{\"type\":\"content_block_stop\",\"index\":$call}"
done
end tool_use

if [ -f "$dir/reverse" ]; then
    # Both at once, the second first.
    send "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"$second\",\"arguments\":{\"path\":\"b.txt\",\"content\":\"new\"},\"_meta\":{\"claudecode/toolUseId\":\"toolu_$$_2\"}}}"
    send "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"$first\",\"arguments\":{\"path\":\"a.txt\"},\"_meta\":{\"claudecode/toolUseId\":\"toolu_$$_1\"}}}"
    receive || exit 1
    receive || exit 1
else
    # One after the other, as Claude Code does.
    send "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"$first\",\"arguments\":{\"path\":\"a.txt\"},\"_meta\":{\"claudecode/toolUseId\":\"toolu_$$_1\"}}}"
    receive || exit 1
    send "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"$second\",\"arguments\":{\"path\":\"b.txt\",\"content\":\"new\"},\"_meta\":{\"claudecode/toolUseId\":\"toolu_$$_2\"}}}"
    receive || exit 1
fi

start; text "finished"; end end_turn
result 20 10
