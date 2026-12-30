#!/usr/bin/env python3
"""Exercise the JavaScript, Rust and provider SDK examples against one local server."""

import argparse
from contextlib import contextmanager
import os
from pathlib import Path
import runpy
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
NATIVE = runpy.run_path(str(ROOT / "examples/retry-client.py"))
DOCKER = runpy.run_path(str(ROOT / "scripts/docker-smoke.py"))


@contextmanager
def docker_server(image):
    containers = {}
    passed = False
    try:
        container, port = DOCKER["start"](image, containers)
        yield "127.0.0.1", port
        DOCKER["stop"](container, 0)
        passed = True
    finally:
        errors = DOCKER["cleanup"](containers, show_logs=not passed)
        if errors:
            message = "Messaging container cleanup failed:\n" + "\n".join(errors)
            if passed:
                raise RuntimeError(message)
            print(message, file=sys.stderr)


def verify(address):
    base = f"http://{address[0]}:{address[1]}"
    env = dict(os.environ, SLEEPAPI_BASE_URL=base, SLEEPAPI_REQUIRE_AWS="1")
    commands = [
        (["node", "examples/messaging-js/demo.mjs", base], 20),
        (["node", "--test", "examples/messaging-js/welcome-retry.test.mjs"], 20),
        (["cargo", "run", "--manifest-path", "clients/rust/Cargo.toml",
          "--locked", "--example", "http_worker", "--", base], 300),
        (["node", "--test", "examples/messaging-js/separate-worker.test.mjs"], 300),
        (["npm", "--prefix", "examples/provider-sdks", "test"], 30),
    ]
    for command, timeout in commands:
        subprocess.run(command, cwd=ROOT, env=env, check=True, timeout=timeout)
        runs = NATIVE["management"](address, "GET", "/runs")
        if runs["active_runs"] != 0:
            raise AssertionError(f"{command[0]} example left {runs['active_runs']} active runs")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--binary", type=Path, help="SleepAPI executable to start on loopback")
    source.add_argument("--image", help="locally built SleepAPI Docker image")
    args = parser.parse_args()
    server = NATIVE["Server"](args.binary.resolve()) if args.binary else docker_server(args.image)
    with server as address:
        verify(address)
