#!/usr/bin/env python3
"""Look for known traps in the commands that the Markdown files tell people to paste."""

import json
from pathlib import Path
import re
import subprocess
import unittest


ROOT = Path(__file__).resolve().parents[1]
IMAGE_RUN = r"\bdocker run\b.*ghcr\.io/givtaj/sleepapi(?![\w-])"
DEMO = r"ghcr\.io/givtaj/sleepapi(:[\w.-]+)?\s+demo\b"
FENCE = re.compile(r"^ *```(\w*).*\n((?:.*\n)*?) *``` *$", re.MULTILINE)


def documents():
    names = subprocess.check_output(["git", "ls-files", "*.md"], cwd=ROOT, text=True)
    for name in names.splitlines():
        if name != "CHANGELOG.md":
            yield name, (ROOT / name).read_text(encoding="utf-8")


def shell_blocks():
    """Yield each shell block as (line number, text) pairs, with continued lines joined."""
    for name, text in documents():
        for block in FENCE.finditer(text):
            if block[1] not in ("sh", "bash", "shell", "zsh", "console"):
                continue
            number = text.count("\n", 0, block.start(2)) + 1
            lines, continued = [], False
            for offset, line in enumerate(block[2].splitlines()):
                line = line.strip()
                if continued:
                    lines[-1] = (lines[-1][0], lines[-1][1][:-1] + line)
                elif line:
                    lines.append((number + offset, line))
                continued = line.endswith("\\")
            yield name, lines


def keeps_the_terminal(command):
    if re.search(DEMO, command) or re.search(r"\s(-d|--detach|--wait)\b", command):
        return False
    cargo_run = r"\bcargo run( --(locked|release|bin sleepapi))*$"
    return any(re.search(p, command) for p in (IMAGE_RUN, r"\bdocker compose up\b", cargo_run))


class DocsTests(unittest.TestCase):
    def test_docker_run_publishes_a_port(self):
        commands = [(name, *line) for name, lines in shell_blocks() for line in lines]
        for name, text in documents():
            prose = FENCE.sub(lambda block: "\n" * block[0].count("\n"), text)
            for code in re.finditer(r"`([^`]+)`", prose):
                number = prose.count("\n", 0, code.start()) + 1
                commands.append((name, number, " ".join(code[1].split())))
        bad = [
            f"{name}:{number}: {command}"
            for name, number, command in commands
            if re.search(IMAGE_RUN, command)
            and not re.search(r"\s-p\s", command)
            and not re.search(DEMO, command)
        ]
        self.assertEqual(bad, [])

    def test_quickstart_run_lives_for_an_hour(self):
        text = (ROOT / "README.md").read_text(encoding="utf-8")
        step = text.index("\n### 2. Script the provider")
        body = re.compile(r"-d '([^']*)'").search(text, step)
        number = text.count("\n", 0, body.start()) + 1
        ttl = json.loads(body[1]).get("ttl_ms")
        self.assertEqual(ttl, 3600000, f"README.md:{number}: {body[0]}")

    def test_shell_comments_have_no_open_quote(self):
        bad = [
            f"{name}:{number}: {line}"
            for name, lines in shell_blocks()
            for number, line in lines
            if line.startswith("#") and any(line.count(quote) % 2 for quote in "'\"`")
        ]
        self.assertEqual(bad, [])

    def test_nothing_follows_a_command_that_keeps_the_terminal(self):
        bad = []
        for name, lines in shell_blocks():
            commands = [(number, line) for number, line in lines if not line.startswith("#")]
            bad += [
                f"{name}:{number}: {command}"
                for number, command in commands[:-1]
                if keeps_the_terminal(command)
            ]
        self.assertEqual(bad, [])


if __name__ == "__main__":
    unittest.main()
