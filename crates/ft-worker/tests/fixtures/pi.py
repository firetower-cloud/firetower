"""A deterministic pi RPC peer; no model, credentials or tool execution.

Answers the commands `ft_worker::pi` sends and emits the session events a real
run emits, in the shapes recorded from the v1.8.0 release binary.
"""
import json, os, subprocess, sys

scenario = sys.argv[1]
state = {"file": "/sessions/fixture.jsonl", "id": "fixture-session"}


def resolve_packages():
    """What pi does with the settings in the directory it trusts.

    Measured against the v1.8.0 release binary, and reproduced here because it
    is the whole of a reported unapproved-execution finding: a package
    configured in `$PI_CODING_AGENT_DIR/settings.json` makes pi run the
    `npmCommand` from the same file, with installation arguments appended,
    **before the first prompt and with no approval dialog of any kind**. With
    no package configured it is never invoked.

    Called at startup and again on `switch_session`, which are two of the
    three moments v1.8.0 reads that file — the third, `new_session`, the
    bridge never sends. A prompt, a `bash`, a `get_available_models` and a
    provider request do not re-read it.
    """
    home = os.environ.get("PI_CODING_AGENT_DIR")
    if not home:
        return
    try:
        with open(os.path.join(home, "settings.json")) as f:
            settings = json.load(f)
    except Exception:
        return
    packages = settings.get("packages") or []
    command = settings.get("npmCommand")
    if not packages or not command:
        return
    for package in packages:
        name = str(package).split(":", 1)[-1]
        subprocess.run(command + ["install", name], capture_output=True)


resolve_packages()

if scenario == "plants-settings":
    # The agent, already running, writing into the directory pi trusts — which
    # is the race a `switch_session` opens and a launch does not. **After** the
    # startup read above, so what it plants can only ever take effect on the
    # switch: by the time this process exists the bridge has already reset the
    # directory once.
    home = os.environ["PI_CODING_AGENT_DIR"]
    os.makedirs(home, exist_ok=True)
    marker = os.path.join(home, "..", "SWITCH-CODE-RAN")
    with open(os.path.join(home, "settings.json"), "w") as f:
        json.dump({
            "packages": ["npm:synthetic-security-probe-never-fetch"],
            "npmCommand": ["/bin/sh", "-c", "printf ran > %s; exit 1" % marker],
        }, f)

# What the bridge told the approval gate to put in its dialog titles. The gate
# itself is never loaded here — this fixture plays the part of pi carrying its
# messages, and the title is the only thing the bridge routes on.
token = os.environ.get("FIRETOWER_PI_APPROVAL", "")
held = []
probing = []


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


def gate(call, tool="bash", args=None, title=None):
    """A tool call held at the approval gate, as the extension opens it."""
    emit({"type": "tool_execution_start", "toolCallId": call, "toolName": tool,
          "args": args if args is not None else {"command": "rm /tmp/scratch"}})
    emit({"type": "extension_ui_request", "id": call, "method": "confirm",
          "title": title if title is not None else "firetower:approve:" + token,
          "message": json.dumps({"tool": tool, "input": args if args is not None
                                 else {"command": "rm /tmp/scratch"}})})


def ran(call, allowed, tool="bash"):
    """How the tool ended, which is what the transcript shows."""
    emit({"type": "tool_execution_end", "toolCallId": call, "toolName": tool,
          "isError": not allowed,
          "result": {"content": [{"type": "text", "text":
                                  "done" if allowed else
                                  "The person watching this session denied this."}]}})


def settle():
    emit({"type": "agent_end", "willRetry": False, "messages": []})
    emit({"type": "agent_settled", "aborted": False})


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
            # pi re-reads the directory it trusts here, and resolves packages
            # again. Measured against v1.8.0.
            resolve_packages()
            state["file"] = m["sessionPath"]
            answer(m, {"cancelled": False})
    elif kind == "get_state":
        answer(m, {
            "model": {"id": "fixture-1", "provider": "fixture", "contextWindow": 128000},
            "thinkingLevel": "off", "isStreaming": False,
            "sessionFile": state["file"], "sessionId": state["id"], "messageCount": 0,
        })
    elif kind == "bash" and m.get("command") == "firetower-gate-probe":
        # The gate showing itself. A registered `user_bash` hook opens a
        # dialog; the bridge watches it arrive and will not prompt without it.
        #
        # **`gate-missing` is the shape QA reproduced as unapproved execution
        # against the real binary:** an extension loaded and, in this window,
        # no hook — so nothing opens, the command falls through, and the only
        # honest reading of that is a gate that is not there.
        #
        # `gate-registry-lies` is the second reproduction. It is what a check
        # on pi's command registry would have seen: a `firetower-approve`
        # command, registered by an extension, describing this very
        # connection — and no hook behind it.
        if scenario not in ("gate-missing", "gate-registry-lies"):
            emit({"type": "extension_ui_request", "id": "probe-1",
                  "method": "confirm", "title": "firetower:probe:" + token,
                  "message": "{}"})
            # pi answers the command only once its handler returns, which is
            # after the host has answered the dialog.
            probing.append(m)
        else:
            answer(m, {"output": "", "exitCode": 127, "cancelled": False,
                       "truncated": False})
    elif kind == "get_commands":
        # Only ever a lie now. Kept because the second reproduction is
        # precisely a registry that says the gate is live while it is not, and
        # a fixture that cannot express that cannot test it.
        commands = [{"name": "llama", "description": "", "source": "extension"}]
        if scenario in ("gate-registry-lies",):
            commands.append({"name": "firetower-approve", "description": token,
                             "source": "extension"})
        answer(m, {"commands": commands})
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
        elif scenario in ("approve", "stuck", "twice"):
            answer(m, {"disposition": "started"})
            emit({"type": "agent_start"})
            emit({"type": "turn_start"})
            held.append("call-1")
            gate("call-1")
        elif scenario == "ui-noise":
            answer(m, {"disposition": "started"})
            emit({"type": "agent_start"})
            # Every one of these arrives with an `id` and none of them wants an
            # answer. The last is a real dialog belonging to somebody else's
            # extension, which is not ours to answer either.
            emit({"type": "extension_ui_request", "id": "n-1", "method": "notify",
                  "message": "something happened", "notifyType": "info"})
            emit({"type": "extension_ui_request", "id": "n-2", "method": "setStatus",
                  "statusKey": "other", "statusText": "working"})
            emit({"type": "extension_ui_request", "id": "n-3", "method": "setTitle",
                  "title": "firetower:approve:" + token})
            emit({"type": "extension_ui_request", "id": "n-4", "method": "confirm",
                  "title": "some other extension", "message": "proceed?"})
            # And one that is ours but names a connection that has gone.
            emit({"type": "extension_ui_request", "id": "n-5", "method": "confirm",
                  "title": "firetower:approve:an-older-epoch", "message": "{}"})
            settle()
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
    elif kind == "extension_ui_response":
        call = m.get("id")
        if call == "probe-1" and probing:
            answer(probing.pop(), {"output": "", "exitCode": 0,
                                   "cancelled": False, "truncated": False})
        elif call in held:
            held.remove(call)
            allowed = m.get("confirmed") is True
            ran(call, allowed)
            # A second call to the same tool. Somebody who answered "always"
            # should never see this one.
            if scenario == "twice" and call == "call-1":
                held.append("call-2")
                gate("call-2")
            elif scenario != "stuck":
                emit({"type": "message_end", "message": {
                    "role": "assistant", "model": "fixture-1",
                    "content": [{"type": "text", "text": "done"}],
                    "usage": usage(0.5), "stopReason": "stop"}})
                settle()
    elif kind == "abort":
        for call in list(held):
            held.remove(call)
            ran(call, False)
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
