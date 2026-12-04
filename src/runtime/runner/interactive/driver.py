"""Container entry point for a trusted, versioned line-protocol interactor."""
import contextlib
import json
import os
import signal
import sys
import time


def stop(code):
    os._exit(code)


# The host distinguishes judge faults (46), learner inactivity (45), WA (44),
# and a successful decision (0). The private envelope never enters the relay.
signal.signal(signal.SIGALRM, lambda *_: stop(46))
signal.alarm(12)
reader = sys.stdin.buffer
try:
    source, problem_input, expected, time_ms = json.loads(reader.readline())
    os.write(1, b'R')
    if reader.read(1) != b'G':
        stop(46)
    budgets = [2.0, time_ms / 1000]
    current = 0
    since = time.monotonic()

    def expire(*_):
        stop(45 if current == 1 else 46)

    def phase(target):
        global current, since
        now = time.monotonic()
        budgets[current] -= now - since
        if budgets[current] <= 0:
            expire()
        current, since = target, now
        signal.setitimer(signal.ITIMER_REAL, budgets[target])

    signal.signal(signal.SIGALRM, expire)
    phase(0)

    def send_line(line):
        if not isinstance(line, str) or '\n' in line or '\r' in line:
            raise ValueError('send_line expects one text line')
        data = (line + '\n').encode()
        if len(data) > 65536:
            stop(46)
        phase(1)
        try:
            while data:
                data = data[os.write(1, data):]
        except BrokenPipeError:
            stop(44)
        phase(0)

    def read_line():
        phase(1)
        line = reader.readline(65537)
        phase(0)
        if len(line) > 65536:
            stop(47)
        if not line:
            return None
        try:
            return line.decode('utf-8').rstrip('\r\n')
        except UnicodeDecodeError:
            stop(44)

    namespace = {'__name__': 'interactor'}
    with open(os.devnull, 'w') as sink, contextlib.redirect_stdout(sink), contextlib.redirect_stderr(sink):
        exec(compile(source, 'interactor.py', 'exec'), namespace)
        verdict = namespace['interact'](problem_input, expected, send_line, read_line)
    stop((0 if verdict else 44) if type(verdict) is bool else 46)
except BaseException:
    stop(46)
