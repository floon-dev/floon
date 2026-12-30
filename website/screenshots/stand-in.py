#!/usr/bin/env python3
"""Stands in for the API that Claude Code talks to, so that the agents in the
pictures work, ask and answer the same way every time: no account, no quota,
and nothing of anyone's sessions. It only listens on this computer.

    stand-in.py <port>

What it answers depends on the last prompt:
    one of ASKS       the agent asks the user, with a choice of answers
    one of ANSWERS    that answer
    anything else     nothing yet: the agent goes on working, until it is
                      interrupted or this ends
"""
import http.server
import json
import sys
import time

ASKS = {
    "Add a delivery choice to the checkout": {
        "questions": [{
            "question": "For the new delivery choice at checkout, which option should be selected by default?",
            "header": "Default",
            "multiSelect": False,
            "options": [
                {"label": "Standard", "description": "Priced by weight, as today."},
                {"label": "Express", "description": "Arrives the next working day."},
                {"label": "Pickup", "description": "Free, in the store."},
            ],
        }],
    },
    "Customers should be able to choose a delivery option": {
        "questions": [{
            "question": "For the new delivery choice at checkout, which options should customers be able to pick from?",
            "header": "Delivery",
            "multiSelect": True,
            "options": [
                {"label": "Standard", "description": "Priced by weight, as today. Arrives in 3 to 5 days."},
                {"label": "Express", "description": "Arrives the next working day, for 6.00 € more."},
                {"label": "Pick up in store", "description": "Free. Ready within two hours."},
            ],
        }],
    },
}
ANSWERS = {
    "how does src/cart/total.ts work out the total?":
        "`totals` in `src/cart/total.ts` adds up price × quantity over the items in the cart, takes the discount "
        "off that subtotal, and adds shipping by weight. VAT is worked out on what is left, so a discount code "
        "also lowers the tax.",
}


def prompt_of(request):
    """What the user wrote last, and whether a tool answered since."""
    for message in reversed(request.get("messages", [])):
        if message["role"] != "user":
            continue
        content = message["content"]
        if isinstance(content, str):
            return content, False
        if any(part.get("type") == "tool_result" for part in content):
            return "", True
        texts = [part["text"] for part in content if part.get("type") == "text"]
        texts = [text for text in texts if not text.startswith("<system-reminder>")]
        if texts:
            return texts[-1], False
    return "", False


class Answers(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_GET(self):
        self.plain({})

    do_HEAD = do_GET

    def plain(self, body):
        data = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def event(self, kind, **data):
        self.wfile.write(f"event: {kind}\ndata: {json.dumps({'type': kind, **data})}\n\n".encode())
        self.wfile.flush()

    def block(self, start, delta):
        self.event("content_block_start", index=0, content_block=start)
        self.event("content_block_delta", index=0, delta=delta)
        self.event("content_block_stop", index=0)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length") or 0))
        if "/messages" not in self.path:
            return self.plain({})
        request = json.loads(body)
        if "count_tokens" in self.path:
            return self.plain({"input_tokens": 18000})
        prompt, _ = prompt_of(request)
        message = {
            "id": f"msg_{time.time_ns()}", "type": "message", "role": "assistant", "model": request["model"],
            "content": [], "stop_reason": None, "stop_sequence": None,
            "usage": {"input_tokens": 4, "output_tokens": 1, "cache_read_input_tokens": 41000, "cache_creation_input_tokens": 1200},
        }
        if not request.get("stream"):
            return self.plain({**message, "content": [{"type": "text", "text": "ok"}], "stop_reason": "end_turn"})
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("connection", "close")
        self.end_headers()
        self.close_connection = True
        try:
            # Without tools it is no turn of the conversation, but something
            # Claude Code wants to know on the side, such as a title.
            asks = next((asks for start, asks in ASKS.items() if start in prompt), None)
            answer = next((text for start, text in ANSWERS.items() if start in prompt), None)
            self.event("message_start", message=message)
            stop = "end_turn"
            if not request.get("tools"):
                self.block({"type": "text", "text": ""}, {"type": "text_delta", "text": "ok"})
            elif asks:
                tool = {"type": "tool_use", "id": f"toolu_{time.time_ns()}", "name": "AskUserQuestion", "input": {}}
                self.block(tool, {"type": "input_json_delta", "partial_json": json.dumps(asks)})
                stop = "tool_use"
            elif answer:
                self.block({"type": "text", "text": ""}, {"type": "text_delta", "text": answer})
            else:
                while True:
                    self.event("ping")
                    time.sleep(2)
            self.event("message_delta", delta={"stop_reason": stop, "stop_sequence": None}, usage={"output_tokens": 120})
            self.event("message_stop")
        except (BrokenPipeError, ConnectionResetError):
            pass


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Answers).serve_forever()
