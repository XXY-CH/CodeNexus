"""Compile source in a fresh jail. Only the bounded artifact goes to stdout."""
import os
from pathlib import Path
import signal
import sys
import zipfile

signal.signal(signal.SIGALRM, lambda *_: os._exit(124))
signal.alarm(int(sys.argv[1]))
language = sys.argv[2]
env = {"PATH": "/usr/bin", "HOME": "/tmp", "TMPDIR": "/tmp", "LC_ALL": "C.UTF-8"}
artifact = Path("submission")
if language == "java":
    env["LD_LIBRARY_PATH"] = str(Path("/usr/bin/javac").resolve().parents[1] / "lib")
    source = "Main.java"
    args = ["/usr/bin/javac", "-J-Xmx256m", "-J-XX:+UseSerialGC", "-J-XX:ActiveProcessorCount=1",
            "-J-XX:CICompilerCount=2", "-proc:none", "-encoding", "UTF-8", source]
elif language == "rust":
    source = "submission.rs"
    args = ["/usr/bin/rustc", "--sysroot", "/usr", "-O", "-C", "debuginfo=0", "--edition", "2021", source, "-o", str(artifact)]
elif language == "go":
    telemetry = Path("/tmp/.config/go/telemetry")
    telemetry.mkdir(parents=True)
    (telemetry / "mode").write_text("off")
    env.update(GOROOT="/usr/lib/go", GOCACHE="/tmp/gocache", GOPATH="/tmp/gopath", GOMAXPROCS="1", CGO_ENABLED="0",
               GOPROXY="off", GOTOOLCHAIN="local", GOTELEMETRY="off")
    source = "main.go"
    args = ["/usr/bin/go", "build", "-p", "1", "-o", str(artifact), source]
else:
    os._exit(125)
Path(source).write_bytes(sys.stdin.buffer.read())
child = os.fork()
if child == 0:
    os.dup2(2, 1)
    try:
        os.execve(args[0], args, env)
    except OSError:
        os._exit(125)
status = os.waitstatus_to_exitcode(os.waitpid(child, 0)[1])
if status != 0:
    os._exit(43 if status == 1 else 125)
if language == "java":
    with zipfile.ZipFile(artifact, "x") as jar:
        for path in sorted(Path.cwd().rglob("*.class")):
            jar.write(path, path.relative_to(Path.cwd()))
with artifact.open("rb") as stream:
    while chunk := stream.read(65536):
        sys.stdout.buffer.write(chunk)
