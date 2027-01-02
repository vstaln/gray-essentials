#!/usr/bin/env python3
import json
import sys

MANIFEST = {
    "name": "{{NAME}}",
    "version": "0.1.0",
    "protocol": "1.1",
    "description": "{{ABOUT}}",
    "tools": [
        {
            "name": "{{TOOL}}",
            "description": "{{ABOUT}}",
            "parameters": {
                "type": "object",
                "properties": {"text": {"type": "string"}},
                "required": ["text"],
            },
        }
    ],
    "commands": ["/{{NAME}}"],
    "command_descriptions": {"/{{NAME}}": "{{ABOUT}}"},
}


def tool(name, args):
    return "you said " + args.get("text", "")


def command(name, words):
    return "you said " + " ".join(words)


def answer(method, params):
    if method == "plugin/manifest":
        return {"result": MANIFEST}
    try:
        if method == "tool/call":
            return {"result": {"content": tool(params["name"], params.get("args") or {})}}
        if method == "command/run":
            return {"result": {"text": command(params["name"], params.get("argv") or [])}}
    except Exception as e:
        return {"result": {"content": str(e), "text": str(e), "is_error": True}}
    return {"error": {"code": -32601, "message": "unknown method " + method}}


if sys.argv[1:] == ["manifest"]:
    print(json.dumps(MANIFEST))
    sys.exit()
for line in sys.stdin:
    ask = json.loads(line)
    if ask.get("method") == "plugin/shutdown":
        break
    if "id" in ask:
        reply = answer(ask["method"], ask.get("params") or {})
        print(json.dumps({"id": ask["id"], **reply}), flush=True)
