#!/usr/bin/env python3
"""A stand-in for the Anthropic API, for tests/prompt.sh and tests/prompt_windows.py.

Listens on a free local port, writes the port number to the file named by the
first argument, and answers every request with a canned command chosen by a
keyword in the question.
"""

import json
import sys
import time
from http.server import BaseHTTPRequestHandler, HTTPServer


def reply_for(question, several, system):
    # The shell is named in the prompt, so the test can see which one manny
    # found, and Windows shells are sent a command they can run.
    shell = system.split("their shell is ", 1)[-1].split(".\n", 1)[0]
    windows = "Their system is Windows" in system
    powershell = windows and "PowerShell" in shell

    def say(text):
        return "Write-Host '%s'" % text if powershell else "echo " + text

    if "vague" in question:
        return "# Which folder do you mean?"
    if "cdtmp" in question:
        return "cd /tmp && myalias"
    if "whichshell" in question:
        return say("shell=" + shell)
    if several and windows:
        return "\n".join(say(nth + " choice") for nth in ("first", "second", "third"))
    if several:
        return "echo first choice\necho second 'choice'\necho third choice"
    return say("asked: " + question)


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        question = body["messages"][0]["content"]
        if "slow" in question:
            time.sleep(1.5)
        text = reply_for(question, "one per line" in body["system"], body["system"])
        answer = {"stop_reason": "end_turn", "content": [{"type": "text", "text": text}]}
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(answer).encode())


server = HTTPServer(("127.0.0.1", 0), Handler)
with open(sys.argv[1], "w") as port_file:
    port_file.write(str(server.server_port))
server.serve_forever()
