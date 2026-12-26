//! Programs that stand for the agents: they write down what they get, and answer always the same.

use std::path::{Path, PathBuf};

use crate::{
    agents::{Agent, Runner},
    dosi::{
        DosiAgent,
        engine::runners::{Answer, Runners},
    },
};

const CLAUDE: &str = r#"#!/bin/sh
here=$(dirname "$0")
printf '%s' "$*" | tr '\n' ' ' >> "$here/arguments"
printf '\n' >> "$here/arguments"
printf '%s' "$KODOSI_DOSI_TOKEN" > "$here/token"
session=""
resumed=no
while [ $# -gt 0 ]; do
  case "$1" in
    --session-id) session="$2"; shift ;;
    --resume) session="$2"; resumed=yes; shift ;;
  esac
  shift
done
if [ "$resumed" = yes ] && [ -e "$here/missing" ]; then
  rm "$here/missing"
  echo "No conversation found with session ID: $session" >&2
  exit 1
fi
echo "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"$session\"}"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$here/input"
  case "$line" in
    *'"subtype":"interrupt"'*)
      echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"rejected","is_error":true}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"result":""}'
      ;;
    *'"content":"slow'*)
      echo '{"type":"assistant","message":{"id":"m2","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"kodosi session read api"}}]}}'
      ;;
    *'"content":"run'*)
      echo '{"type":"assistant","message":{"id":"m3","content":[{"type":"tool_use","id":"t2","name":"Bash","input":{"command":"'"$(cat "$here/command")"'"}}]}}'
      ;;
    *'"type":"user"'*)
      echo '{"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Two "}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"need you."}}}'
      echo '{"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"Two need you."}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"result":"Two need you."}'
      ;;
  esac
done
"#;

const COPILOT: &str = r#"#!/usr/bin/env python3
import json, os, sys

here = os.path.dirname(os.path.abspath(__file__))

def send(obj):
    b = json.dumps(obj).encode()
    sys.stdout.buffer.write(f"Content-Length: {len(b)}\r\n\r\n".encode() + b)
    sys.stdout.buffer.flush()

def recv():
    length = None
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        s = line.decode().strip()
        if not s:
            if length is not None:
                break
            continue
        if s.lower().startswith("content-length:"):
            length = int(s.split(":", 1)[1].strip())
    return json.loads(sys.stdin.buffer.read(length).decode())

sid = None
while True:
    msg = recv()
    if msg is None:
        break
    with open(os.path.join(here, "copilot_log"), "a") as f:
        f.write(json.dumps(msg) + "\n")
    method = msg.get("method")
    rid = msg.get("id")
    params = msg.get("params") or {}
    if method == "session.resume":
        missing = os.path.join(here, "missing")
        if os.path.exists(missing):
            os.remove(missing)
            send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32603, "message": f"Session not found: {params.get('sessionId')}"}})
            continue
        sid = params.get("sessionId")
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": sid}})
    elif method == "session.create":
        sid = params.get("sessionId") or "cp-created"
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": sid}})
    elif method == "session.send":
        if params.get("prompt") == "ambiguous" and not os.path.exists(os.path.join(here, "accepted")):
            open(os.path.join(here, "accepted"), "w").close()
            sys.exit(1)
        send({"jsonrpc": "2.0", "id": rid, "result": {"messageId": "u1"}})
        prompt = params.get("prompt", "")
        if prompt == "fail then idle":
            for kind in ["session.error", "session.idle"]:
                send({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":sid,"event":{"type":kind,"data":{"message":"provider error"}}}})
            continue
        send({"jsonrpc": "2.0", "method": "session.event", "params": {"sessionId": sid, "event": {"type": "assistant.message_delta", "data": {"messageId": "m1", "deltaContent": "Copilot: "}}}})
        send({"jsonrpc": "2.0", "method": "session.event", "params": {"sessionId": sid, "event": {"type": "assistant.message", "data": {"messageId": "m1", "content": f"Copilot: {prompt}"}}}})
        send({"jsonrpc": "2.0", "method": "session.event", "params": {"sessionId": sid, "event": {"type": "session.idle", "data": {}}}})
"#;

pub(super) struct Stub {
    agent: Agent,
    program: PathBuf,
}

impl Stub {
    pub(super) fn new(base: &Path, agent: Agent) -> Self {
        let program = base.join("stub");
        Self { agent, program }
    }

    pub(super) fn write(base: &Path, agent: Agent) {
        let script = match agent {
            Agent::Copilot => COPILOT,
            _ => CLAUDE,
        };
        kodosi_os::process::write_program(&base.join("stub"), script).unwrap();
    }
}

impl Runners for Stub {
    fn installed(&self) -> Answer<Vec<DosiAgent>> {
        let here = self.agent;
        let known = Agent::FOR_DOSI.map(|agent| DosiAgent {
            agent,
            installed: agent == here,
        });
        Box::pin(async move { known.to_vec() })
    }

    fn runner(&self, _: Agent, _: String) -> Answer<Result<Runner, String>> {
        let runner = Runner {
            program: self.program.clone(),
            path: std::env::var_os("PATH"),
            variables: Vec::new(),
        };
        Box::pin(async move { Ok(runner) })
    }
}
