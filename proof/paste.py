"""Paste one shell block of a README into an interactive zsh without settings; curl is a stand-in that only prints its name."""
import os, pty, re, select, sys, time
text = open(sys.argv[1], encoding="utf-8").read()
block = re.search(r"```sh\n(.*?)```", text.split(sys.argv[2], 1)[1], re.S).group(1)
pid, fd = pty.fork()
if pid == 0:
    os.environ.update(PS1="READY> ", HOME="/nonexistent", TERM="dumb")
    os.execv("/bin/zsh", ["zsh", "-f", "-i"])
def read(seconds):
    out, end = b"", time.time() + seconds
    while time.time() < end:
        if select.select([fd], [], [], 0.2)[0]:
            try: out += os.read(fd, 65536)
            except OSError: break
    return out.decode(errors="replace")
read(1)
os.write(fd, b"curl() { print CALLED-$#; }\n"); read(1)
os.write(fd, block.encode().replace(b"\n", b"\r"))
seen = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", read(3)).replace("\r", "")
print("requests that ran:", len(re.findall(r"^CALLED-\d+", seen, re.M)), "| ends waiting at quote>:", seen.rstrip().endswith("quote>"))
os.write(fd, b"\x03"); read(0.5); os.write(fd, b"exit\r"); read(0.5); os.close(fd); os.waitpid(pid, 0)
