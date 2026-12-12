# Kept scans (the cache)

Back to the [README](../README.md). See also: [commands and output](commands.md).

A scan holds the names of your directories and of your large files. That is private data, so
the default is: no file. `top`, `tree` and `explain` scan the path and answer from memory.

`--keep` saves the scan in the current directory as `chonkmap-scan-<id>.cache` (owner only). The
file is in plain view on purpose: you, or the agent that made it, see it as a new file and delete
it. `chonkmap clean` deletes the kept scans of the current directory. A run of the tool in that
directory also deletes kept scans older than 24 hours (`CHONKMAP_CACHE_TTL` sets seconds).
Queries find a kept scan only from the directory that holds it. The tool has no central cache
directory. Do not commit the file: it holds the names of your files.
A query writes only with `--keep`. A file that you name with `--cache FILE` is yours: the tool
does not delete it.

## Cache age

`top`, `tree` and `explain` read a kept scan that covers the path. If it is older than 60 seconds
they scan the path again, answer from memory, and say so. They write the new scan only with
`--keep`. `--max-age 5m`, `--max-age 0` or `--max-age never` change
the limit. A scan of a full volume is not started again automatically: you get a warning with
the age.
If no kept scan covers the path, a query scans it first. A query never starts a scan of a large full
volume (more than 500,000 files; `CHONKMAP_BIG_VOLUME` sets another limit): run `chonkmap scan /`
for that. A scan that a query starts also stops after 500,000 entries (the same limit), with an
error: for a large directory such as the home folder, run `chonkmap scan ~ --keep` first. A small volume (a disk image, a USB stick) is scanned as a directory is. `scan` has
no default path.
If fresh scans overlap, the scan with the widest root answers, because it knows more partners
of shared blocks. If no scan is fresh, the scan with the most specific root is made again.
`--no-cache` on a query reads no kept scan: it scans the path and answers from memory.
