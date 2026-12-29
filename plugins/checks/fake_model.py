"""A stand-in for the model Claude Code talks to in the plugin checks.

It answers the Messages API on a port of this machine, and keeps what it was
sent. A prompt that says `permission` gets a Bash call after some seconds, for
which Claude Code asks, and one that says `slowly` an answer that takes some
more.
"""

import json
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

TOOL_INPUT = {"command": "touch made-by-the-check", "description": "Create a file"}
# How long it thinks before it calls the tool, in seconds.
THINKS = 3
SLOW_ANSWER = [*["word "] * 40, "the end."]


def texts(message: dict) -> list[str]:
    content = message["content"]
    blocks = [{"type": "text", "text": content}] if isinstance(content, str) else content
    return [block.get("text", f"<{block['type']}>") for block in blocks]


def said(message: dict) -> list[str]:
    """What the user wrote in it."""
    return [text for text in texts(message) if not text.startswith("<system-reminder")]


class FakeModel:
    """The server, running until it is closed."""

    def __init__(self) -> None:
        self.requests: list[dict] = []
        model = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self) -> None:
                body = json.loads(self.rfile.read(int(self.headers.get("content-length") or 0)) or "{}")
                if "messages" not in body or "count_tokens" in self.path:
                    self.reply({"input_tokens": 10})
                    return
                model.requests.append(body)
                self.answer(body)

            def do_GET(self) -> None:
                self.reply({})

            def reply(self, data: dict) -> None:
                raw = json.dumps(data).encode()
                self.send_response(200)
                self.send_header("content-type", "application/json")
                self.send_header("content-length", str(len(raw)))
                self.end_headers()
                self.wfile.write(raw)

            def answer(self, body: dict) -> None:
                # Claude Code adds messages of its own, with another role, after it.
                asked = " ".join(said([m for m in body["messages"] if m["role"] == "user"][-1]))
                has_tools = any(tool.get("name") == "Bash" for tool in body.get("tools", []))
                wants_tool = has_tools and "permission" in asked and "<tool_result>" not in asked
                slowly = has_tools and "slowly" in asked
                if wants_tool:
                    block = {"type": "tool_use", "id": f"toolu_{time.time_ns()}", "name": "Bash", "input": {}}
                    deltas = [{"type": "input_json_delta", "partial_json": json.dumps(TOOL_INPUT)}]
                else:
                    block = {"type": "text", "text": ""}
                    deltas = [{"type": "text_delta", "text": word} for word in (SLOW_ANSWER if slowly else ["Fine."])]
                head = {
                    "id": f"msg_{time.time_ns()}",
                    "type": "message",
                    "role": "assistant",
                    "model": body.get("model"),
                    "content": [],
                    "stop_reason": None,
                    "stop_sequence": None,
                    "usage": {"input_tokens": 10, "output_tokens": 1},
                }
                why = "tool_use" if wants_tool else "end_turn"
                if not body.get("stream"):
                    self.reply(head | {"content": [block | {"text": "Fine."}], "stop_reason": "end_turn"})
                    return
                if wants_tool:
                    time.sleep(THINKS)
                self.send_response(200)
                self.send_header("content-type", "text/event-stream")
                self.end_headers()
                try:
                    self.emit("message_start", message=head)
                    self.emit("content_block_start", index=0, content_block=block)
                    for delta in deltas:
                        self.emit("content_block_delta", index=0, delta=delta)
                        time.sleep(0.25 if slowly else 0)
                    self.emit("content_block_stop", index=0)
                    self.emit("message_delta", delta={"stop_reason": why, "stop_sequence": None}, usage={"output_tokens": 5})
                    self.emit("message_stop")
                except (BrokenPipeError, ConnectionResetError):
                    pass  # interrupted

            def emit(self, kind: str, **data) -> None:
                self.wfile.write(f"event: {kind}\ndata: {json.dumps({'type': kind, **data})}\n\n".encode())
                self.wfile.flush()

            def log_message(self, *args) -> None:
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def prompts(self) -> list[list[str]]:
        """What the user sent, each prompt once and in blocks. Claude Code
        also asks the model for things of its own, such as a title: those have
        no tools."""
        sent = max((r["messages"] for r in self.requests if r.get("tools")), key=len, default=[])
        prompts = [said(m) for m in sent if m["role"] == "user"]
        return [blocks for blocks in prompts if blocks and "<tool_result>" not in blocks]

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()
