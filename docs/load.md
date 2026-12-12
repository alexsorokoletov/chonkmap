# Load on the machine

Back to the [README](../README.md).

A large scan loads the kernel file-system locks for all programs. The defaults are careful:
2 threads, utility priority, and a governor that drops to 1 thread when the kernel gets slow.
`--background` uses the efficiency cores. Read the incident note in
[docs/design/REPORT.md](design/REPORT.md) before you use `--threads 4` or more on a
full volume.
