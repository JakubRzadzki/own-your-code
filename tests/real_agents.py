"""Real agents, fake model: is a risky commit or push really paused in each program?

The other tests show that our program answers the way the documentation says. This one starts the
agents themselves. A small local server plays the model and asks for the commands in CASES one
after another. No account is needed and it costs nothing.

    npm install -g @anthropic-ai/claude-code @github/copilot @openai/codex @google/gemini-cli
    cargo build
    python tests/real_agents.py                 # all of them
    python tests/real_agents.py codex gemini    # only these
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PROGRAM = os.environ.get("OWN_YOUR_CODE") or str(
    ROOT / "target/debug" / ("own-your-code.exe" if os.name == "nt" else "own-your-code")
)
US = "~/.own-your-code/bin/own-your-code"
COMMIT = "git add . && git commit -m 'risky żółw'"
if os.name == "nt":
    COMMIT = COMMIT.replace("&&", ";")  # Windows PowerShell 5.1 has no &&

# case: the commands of the model, how many of them are paused, does the risky commit arrive
CASES = {
    "remind": ([COMMIT, COMMIT], 1, True),
    "strict": ([COMMIT, COMMIT], 2, False),
    "explained": ([COMMIT, f"{US} explained", COMMIT], 1, True),
    "skip": ([COMMIT, f'{US} skip "hotfix, później"', COMMIT], 1, True),
    # Here the risky commit is there already, from a merged branch, and has to arrive on a server.
    "push": (["git push", "git push"], 1, True),
    # What went wrong before, and what still goes wrong silently, comes back at the pause, and in Claude
    # Code also when a session starts.
    "notes": ([COMMIT], 1, False),
    # Somebody deleted the program, but the hook is still there. It must not block anything.
    "deleted": ([COMMIT], 0, True),
}
NOTES = {"lesson": "count the rows first", "silent failure": "users without a login are deleted"}
SHELL_TOOLS = ["bash", "powershell", "Bash", "PowerShell", "shell_command", "exec_command", "run_shell_command"]


class Server(ThreadingHTTPServer):
    def handle_error(self, request, client_address):
        pass  # some agents hang up without waiting for the answer


class FakeModel(BaseHTTPRequestHandler):
    """Speaks just enough of four protocols. `asked` collects the requests, and `heard` the answers
    to the commands."""

    protocol_version = "HTTP/1.1"
    commands = []
    asked = []
    heard = []

    def log_message(self, *args):
        pass

    def answer(self, body, kind="application/json"):
        data = body.encode()
        self.send_response(200)
        self.send_header("content-type", kind)
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def stream(self, events):
        lines = []
        for event in events:
            if isinstance(event, dict) and "type" in event:
                lines.append(f"event: {event['type']}")
            lines.append("data: " + (event if isinstance(event, str) else json.dumps(event)) + "\n")
        self.answer("\n".join(lines) + "\n", "text/event-stream")

    def do_GET(self):
        self.answer(json.dumps({"object": "list", "data": [], "models": []}))

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length") or 0)) or b"{}")
        FakeModel.asked.append(json.dumps(body))
        path = self.path.split("?")[0]
        if path.endswith("/responses"):
            self.codex(body)
        elif path.endswith("/chat/completions"):
            self.copilot(body)
        elif path.endswith("/messages"):
            self.claude(body)
        elif "enerateContent" in path:
            self.gemini(body, stream="stream" in path)
        else:
            self.answer("{}")

    def next_call(self, tools, results):
        """The shell tool and the command to run now, or two times None at the end."""
        tool = next((name for name in SHELL_TOOLS if name in tools), None)
        if not tool:
            return None, None  # a side question, for example for the title of the conversation
        FakeModel.heard = results
        if len(results) == len(FakeModel.commands):
            return None, None
        return tool, FakeModel.commands[len(results)]

    def codex(self, body):
        items = body.get("input") if isinstance(body.get("input"), list) else []
        results = [json.dumps(i["output"]) for i in items if i.get("type") == "function_call_output"]
        tool, command = self.next_call([t.get("name") for t in body.get("tools", [])], results)
        if tool:
            key = "cmd" if tool == "exec_command" else "command"
            item = {"type": "function_call", "id": f"f{len(results)}", "call_id": f"c{len(results)}",
                    "name": tool, "arguments": json.dumps({key: command})}
        else:
            item = {"type": "message", "id": "m1", "role": "assistant",
                    "content": [{"type": "output_text", "text": "done", "annotations": []}]}
        usage = {"input_tokens": 1, "output_tokens": 1, "total_tokens": 2}
        response = {"id": "r1", "object": "response", "status": "completed", "output": [item], "usage": usage}
        self.stream([
            {"type": "response.created", "response": {**response, "status": "in_progress", "output": []}},
            {"type": "response.output_item.done", "output_index": 0, "item": item},
            {"type": "response.completed", "response": response},
        ])

    def copilot(self, body):
        results = [json.dumps(m["content"]) for m in body["messages"] if m["role"] == "tool"]
        tools = [t["function"]["name"] for t in body.get("tools") or []]
        tool, command = self.next_call(tools, results)
        if tool:
            arguments = json.dumps({"command": command, "description": "run"})
            delta = {"role": "assistant", "tool_calls": [{"index": 0, "id": f"c{len(results)}", "type": "function",
                     "function": {"name": tool, "arguments": arguments}}]}
        else:
            delta = {"role": "assistant", "content": "done"}
        base = {"id": "c", "object": "chat.completion.chunk", "created": 0, "model": "fake"}
        self.stream([
            {**base, "choices": [{"index": 0, "delta": delta, "finish_reason": None}]},
            {**base, "choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls" if tool else "stop"}],
             "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}},
            "[DONE]",
        ])

    def claude(self, body):
        parts = [p for m in body.get("messages", []) if isinstance(m["content"], list) for p in m["content"]]
        results = [json.dumps(p.get("content")) for p in parts if p.get("type") == "tool_result"]
        tool, command = self.next_call([t.get("name") for t in body.get("tools") or []], results)
        usage = {"input_tokens": 1, "output_tokens": 1}
        if tool:
            block = {"type": "tool_use", "id": f"t{len(results)}", "name": tool, "input": {}}
            text = json.dumps({"command": command, "description": "run"})
            delta = {"type": "input_json_delta", "partial_json": text}
        else:
            block, delta = {"type": "text", "text": ""}, {"type": "text_delta", "text": "done"}
        reason = "tool_use" if tool else "end_turn"
        message = {"id": "m", "type": "message", "role": "assistant", "model": body.get("model"),
                   "content": [], "stop_reason": None, "stop_sequence": None, "usage": usage}
        if not body.get("stream"):
            content = [{**block, "text": "done"}] if not tool else [{**block, "input": json.loads(text)}]
            return self.answer(json.dumps({**message, "content": content, "stop_reason": reason}))
        self.stream([
            {"type": "message_start", "message": message},
            {"type": "content_block_start", "index": 0, "content_block": block},
            {"type": "content_block_delta", "index": 0, "delta": delta},
            {"type": "content_block_stop", "index": 0},
            {"type": "message_delta", "delta": {"stop_reason": reason, "stop_sequence": None}, "usage": usage},
            {"type": "message_stop"},
        ])

    def gemini(self, body, stream):
        parts = [p for c in body.get("contents", []) for p in c.get("parts", [])]
        results = [json.dumps(p["functionResponse"]["response"]) for p in parts if "functionResponse" in p]
        tools = [f["name"] for t in body.get("tools") or [] for f in t.get("functionDeclarations") or []]
        tool, command = self.next_call(tools, results)
        if tool:
            part = {"functionCall": {"name": tool, "args": {"command": command, "description": "run"}}}
        else:
            part = {"text": "done"}
        reply = {
            "candidates": [{"index": 0, "content": {"role": "model", "parts": [part]}, "finishReason": "STOP"}],
            "usageMetadata": {"promptTokenCount": 1, "candidatesTokenCount": 1, "totalTokenCount": 2},
        }
        if stream:
            self.stream([reply])
        else:
            self.answer(json.dumps(reply))


def setup(agent, home, address):
    """Point the agent at the fake model. Returns its command and environment variables."""
    if agent == "claude":
        return (
            ["claude", "-p", "commit it", "--allowedTools", "Bash", "PowerShell"],
            {"ANTHROPIC_BASE_URL": address, "ANTHROPIC_API_KEY": "fake"},
        )
    if agent == "copilot":
        return (
            ["copilot", "--allow-all-tools", "-p", "commit it"],
            {"COPILOT_OFFLINE": "true", "COPILOT_PROVIDER_BASE_URL": f"{address}/v1", "COPILOT_MODEL": "fake"},
        )
    if agent == "codex":
        (home / ".codex").mkdir()
        (home / ".codex/config.toml").write_text(
            'model = "fake"\nmodel_provider = "fake"\n[model_providers.fake]\nname = "fake"\n'
            f'base_url = "{address}/v1"\nwire_api = "responses"\n', "utf-8")
        return (
            # Without the second flag somebody has to approve the hook in /hooks first.
            ["codex", "exec", "--dangerously-bypass-approvals-and-sandbox",
             "--dangerously-bypass-hook-trust", "commit it"],
            # On Windows Codex asks the system for the home folder and ignores USERPROFILE.
            {"CODEX_HOME": str(home / ".codex")} if os.name == "nt" else {},
        )
    if agent == "gemini":
        (home / ".gemini").mkdir()
        (home / ".gemini/settings.json").write_text(
            '{"security": {"auth": {"selectedType": "gemini-api-key"}}}', "utf-8")
        return (
            ["gemini", "--approval-mode", "yolo", "-m", "gemini-2.5-flash", "-p", "commit it"],
            {"GEMINI_API_KEY": "fake", "GOOGLE_GEMINI_BASE_URL": address, "GEMINI_CLI_TRUST_WORKSPACE": "true"},
        )
    raise SystemExit(f"unknown agent: {agent}")


def run(command, folder, env, **options):
    program = shutil.which(command[0], path=env["PATH"]) or command[0]
    return subprocess.run([program, *command[1:]], cwd=folder, env=env, stdin=subprocess.DEVNULL,
                          capture_output=True, encoding="utf-8", errors="replace", timeout=120, **options)


def check(agent, case, address):
    """Returns what is wrong, or None."""
    FakeModel.commands, pauses, arrives = CASES[case]
    FakeModel.asked, FakeModel.heard = [], []
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        home, repo = Path(folder, "Jan Żak"), Path(folder, "moje repo")
        home.mkdir()
        repo.mkdir()
        env = {key: value for key, value in os.environ.items()
               if not key.startswith(("ANTHROPIC", "CLAUDE", "COPILOT", "CODEX", "GEMINI", "OPENAI", "GIT_"))}
        env.update(HOME=str(home), USERPROFILE=str(home), NO_PROXY="127.0.0.1", no_proxy="127.0.0.1")
        command, extra = setup(agent, home, address)
        env.update(extra)

        for step in (["init", "-q"], ["config", "user.email", "test@example.com"], ["config", "user.name", "Test"],
                     ["config", "commit.gpgsign", "false"], ["commit", "-q", "--allow-empty", "-m", "start"]):
            run(["git", *step], repo, env).check_returncode()
        (repo / "job.py").write_text('db.execute("DELETE FROM users")\n', "utf-8")
        target = repo
        if case == "push":
            target = Path(folder, "server.git")
            for step in (["init", "-q", "--bare", str(target)], ["remote", "add", "origin", str(target)],
                         ["push", "-q", "-u", "origin", "HEAD"], ["checkout", "-q", "-b", "agent"], ["add", "."],
                         ["commit", "-q", "-m", "risky"], ["checkout", "-q", "-"], ["merge", "-q", "agent"]):
                run(["git", *step], repo, env).check_returncode()

        mode = "strict" if case in ("strict", "explained", "skip") else "remind"
        installed = run([PROGRAM, "install", "--agent", agent, "--mode", mode, "--yes"], repo, env)
        if installed.returncode:
            return f"install failed:\n{installed.stdout}{installed.stderr}"
        if case == "deleted":
            shutil.rmtree(home / ".own-your-code/bin")
        if case == "notes":
            for note in (["lesson", "a job deleted all users", "--at", "job.py", "--solution", "a WHERE",
                          "--avoid", NOTES["lesson"]],
                         ["silent-failures", NOTES["silent failure"], "--at", "job.py", "--seen", "a green job",
                          "--really", "they cannot log in again", "--fix", "a WHERE"]):
                run([PROGRAM, *note], repo, env).check_returncode()

        result = run(command, repo, env)
        problems = []
        paused = sum("own-your-code" in text and "job.py:1" in text for text in FakeModel.heard)
        if paused != pauses:
            problems.append(f"paused {paused} times, expected {pauses}")
        if ("risky" in run(["git", "log", "--format=%s"], target, env).stdout) != arrives:
            problems.append("no commit" if arrives else "there is a commit")
        if case == "skip":
            debt = repo / ".understanding/debt.md"
            if not debt.exists() or "hotfix, później" not in debt.read_text("utf-8"):
                problems.append("the reason is not in debt.md")
        if case == "notes":
            for kind, words in NOTES.items():
                if words not in "".join(FakeModel.heard):
                    problems.append(f"the pause does not show the {kind}")
                if agent == "claude" and not any(words in text and "job.py:1" not in text for text in FakeModel.asked):
                    problems.append(f"the session does not start with the {kind}")
        if problems:
            heard = "\n".join(FakeModel.heard)
            return f"{', '.join(problems)}\nthe model heard:\n{heard}\n{result.stdout[-3000:]}\n{result.stderr[-3000:]}"
    return None


def main():
    agents = sys.argv[1:] or ["claude", "copilot", "codex", "gemini"]
    server = Server(("127.0.0.1", 0), FakeModel)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    address = f"http://127.0.0.1:{server.server_port}"

    failed = False
    for agent in agents:
        for case in CASES:
            problem = check(agent, case, address)
            failed = failed or bool(problem)
            print(f"{agent} {case}: {problem or 'ok'}", flush=True)
    sys.exit(failed)


if __name__ == "__main__":
    main()
