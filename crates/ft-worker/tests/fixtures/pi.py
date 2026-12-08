"""A deterministic pi RPC peer; no model, credentials or tool execution.

Answers the commands `ft_worker::pi` sends and emits the session events a real
run emits, in the shapes recorded from the v1.8.0 release binary.
"""
import json, sys

scenario = sys.argv[1]
state = {"file": "/sessions/fixture.jsonl", "id": "fixture-session"}


def emit(record):
    print(json.dumps(record), flush=True)


def answer(m, data=None, success=True, error=None):
    out = {"type": "response", "command": m["type"], "success": success}
    if "id" in m:
        out["id"] = m["id"]
    if data is not None:
        out["data"] = data
    if error is not None:
        out["error"] = error
    emit(out)


def usage(cost=0.5, provider=False):
    return {
        "input": 100, "output": 20, "cacheRead": 0, "cacheWrite": 0,
        "reasoning": 0, "totalTokens": 120,
        "cost": {"input": 0.4, "output": 0.1, "cacheRead": 0, "cacheWrite": 0,
                 "total": cost, "totalFromProvider": provider},
    }


def run(text):
    """One agent run: a streamed reply, then the events that end it."""
    emit({"type": "agent_start"})
    emit({"type": "turn_start"})
    emit({"type": "message_start", "message": {"role": "user", "content": text}})
    emit({"type": "message_end", "message": {"role": "user", "content": text}})
    emit({"type": "message_start", "message": {
        "role": "assistant", "content": [], "stopReason": "pending", "usage": usage(0)}})
    emit({"type": "message_update", "usage": usage(0),
          "assistantMessageEvent": {"type": "text_start", "contentIndex": 0}})
    emit({"type": "message_update", "usage": usage(0),
          "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "the answer"}})
    emit({"type": "message_update", "usage": usage(0),
          "assistantMessageEvent": {"type": "text_end", "contentIndex": 0, "content": "the answer"}})
    emit({"type": "message_end", "message": {
        "role": "assistant", "model": "fixture-1", "provider": "fixture",
        "content": [{"type": "text", "text": "the answer"}],
        "usage": usage(0.5, scenario == "billed"), "stopReason": "stop"}})
    emit({"type": "turn_end", "message": {"role": "assistant"}, "toolResults": []})
    # Every message the run produced, repeated — which the bridge abridges.
    emit({"type": "agent_end", "willRetry": False,
          "messages": [{"role": "user", "content": text},
                       {"role": "assistant", "content": [{"type": "text", "text": "the answer"}]}]})
    emit({"type": "agent_settled", "aborted": False})


for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    m = json.loads(line)
    kind = m.get("type")

    if kind == "set_auto_retry":
        if scenario == "retry-refused":
            answer(m, success=False, error="auto retry cannot be changed")
        elif scenario == "noise":
            # A line that is not a record at all, on the stream reserved for
            # them. Real pi would not; a pi wrapped in something that prints
            # would.
            print("this is not a record", flush=True)
        else:
            answer(m)
    elif kind == "switch_session":
        if scenario == "resume-cancelled":
            answer(m, {"cancelled": True})
        elif scenario == "resume-silently-new":
            # What pi really does with a path it cannot open: a brand new empty
            # session, reported as a success.
            state["file"] = "/sessions/something-else.jsonl"
            state["id"] = "a-different-session"
            answer(m, {"cancelled": False})
        else:
            state["file"] = m["sessionPath"]
            answer(m, {"cancelled": False})
    elif kind == "get_state":
        answer(m, {
            "model": {"id": "fixture-1", "provider": "fixture", "contextWindow": 128000},
            "thinkingLevel": "off", "isStreaming": False,
            "sessionFile": state["file"], "sessionId": state["id"], "messageCount": 0,
        })
    elif kind == "get_session_stats":
        answer(m, {
            "sessionFile": state["file"], "sessionId": state["id"],
            "tokens": {"input": 100, "output": 20, "cacheRead": 0, "cacheWrite": 0, "total": 120},
            "cost": 0.5,
            "contextUsage": {"tokens": 120, "contextWindow": 128000, "percent": 0.09},
        })
    elif kind == "set_model" or kind == "set_thinking_level":
        answer(m, success=False, error="no such thing here")
    elif kind == "prompt":
        if scenario == "handled":
            # An extension command consumed it. No run, so no agent_settled —
            # a client that waits for one waits for ever.
            answer(m, {"disposition": "handled"})
        elif scenario == "refused":
            answer(m, success=False, error="No model selected")
        else:
            answer(m, {"disposition": "started"})
            if scenario == "abortable":
                emit({"type": "agent_start"})
                emit({"type": "turn_start"})
                emit({"type": "message_start", "message": {
                    "role": "assistant", "content": [], "stopReason": "pending", "usage": usage(0)}})
                emit({"type": "message_update", "usage": usage(0),
                      "assistantMessageEvent": {"type": "text_start", "contentIndex": 0}})
            else:
                run(m.get("message", ""))
    elif kind == "abort":
        emit({"type": "message_end", "message": {
            "role": "assistant", "model": "fixture-1",
            "content": [{"type": "text", "text": "half"}],
            "usage": usage(0), "stopReason": "aborted",
            "errorMessage": "Request was aborted"}})
        emit({"type": "agent_end", "willRetry": False, "messages": []})
        emit({"type": "agent_settled", "aborted": True})
        answer(m)
    else:
        answer(m, success=False, error="unknown command")
