"""Run external programs with a time limit, killing the whole process group."""

import os
import resource
import signal
import subprocess
from dataclasses import dataclass


@dataclass
class Result:
    code: int
    out: str
    err: str
    timed_out: bool = False


def _limits():
    """Applied to the child: no big files, bounded CPU time."""
    try:
        resource.setrlimit(resource.RLIMIT_FSIZE, (50_000_000, 50_000_000))
        resource.setrlimit(resource.RLIMIT_CPU, (600, 600))
    except (ValueError, OSError):
        pass


def run(cmd, cwd, stdin="", timeout=30.0, env=None):
    """Run `cmd` in `cwd`; on timeout kill it and everything it started."""
    full_env = dict(os.environ)
    full_env.update(env or {})
    try:
        proc = subprocess.Popen(
            cmd,
            cwd=cwd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=full_env,
            start_new_session=True,
            preexec_fn=_limits,
            text=True,
            errors="replace",
        )
    except OSError as error:
        return Result(127, "", str(error))
    try:
        out, err = proc.communicate(stdin, timeout=timeout)
        return Result(proc.returncode, out, err)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except OSError:
            pass
        out, err = proc.communicate()
        return Result(-9, out or "", err or "", timed_out=True)
