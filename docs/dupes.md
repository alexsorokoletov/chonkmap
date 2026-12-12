# Duplicates

Back to the [README](../README.md).

`dupes DIR` finds files with equal content that do not share blocks. It is the only command
that reads file contents. The reads are staged: the size (no read), 128 KiB of each candidate,
then 1 MiB of samples. The result of that is "probable"; `--confirm` reads the full files.
`--max-read` is the read budget (default 2 GB), `--min` the smallest file (default 10 MB).
The reads bypass the file cache of the system and use throttled I/O.
Design and costs: [docs/design/DUPES.md](design/DUPES.md).
