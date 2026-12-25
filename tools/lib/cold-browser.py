"""Put the browser out of the machine's memory: its next start is a cold one.

Issue #1458: a browser that starts cold may never show the page it has painted, and
on a machine that has run it before nobody would ever see that. Needs no rights and
harms nobody: what is read again comes from the disk.
"""

import os

TOPS = ("/opt/google/chrome", "/usr/share/fonts", "/usr/lib/x86_64-linux-gnu")

forgotten = 0
for top in TOPS:
    for folder, _, names in os.walk(top):
        for name in names:
            try:
                fd = os.open(os.path.join(folder, name), os.O_RDONLY | os.O_NONBLOCK)
            except OSError:
                continue
            try:
                os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
                forgotten += 1
            except OSError:
                pass
            finally:
                os.close(fd)
print(f"{forgotten} files put out of memory")
