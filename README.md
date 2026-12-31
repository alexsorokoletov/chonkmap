<p align="center"><img src="docs/media/icon-128.png" width="96" alt="chonkmap: a hamster with a loupe"></p>

<h1 align="center">chonkmap</h1>

<p align="center"><b>The disk map for coding agents.</b><br>
What uses the real space on a Mac, and how many bytes really come back when you delete it.</p>

<p align="center">
  <a href="https://github.com/alexsorokoletov/chonkmap/raw/main/docs/media/chonkmap-launch.mp4"><img src="docs/media/chonkmap-demo.gif" width="880" alt="chonkmap launch film: the hamster audits a disk map, finds the real reclaimable bytes, and hands JSON to an agent"></a><br>
  <sub><a href="https://github.com/alexsorokoletov/chonkmap/raw/main/docs/media/chonkmap-launch.mp4">Watch with sound (37 s)</a></sub>
</p>

```
brew install alexsorokoletov/tap/chonkmap
```

Nobody cleans a disk by hand anymore. You ask your agent. But the agent needs a map, and on a Mac
`du` gives it the wrong one: APFS clones, hard links and snapshots make files look bigger than the
space you get back.

So chonkmap is a disk map for agents: small, fast, read-only, with JSON output.
It tells the agent which paths really free space, and how many bytes come back.
It never deletes or changes a file.

```
chonkmap top ~/Library -n 15       # the 15 largest items, with the bytes that come back
chonkmap explain ~/Library/Caches  # why a path frees what it frees
chonkmap scan ~ --keep             # keep the scan: later queries answer in milliseconds
chonkmap dupes ~/Downloads         # real copies with equal content
chonkmap recent --since 1h         # which directories got data in the last hour, with no scan
chonkmap --help                    # the full interface; sufficient for an agent
```

All commands: [docs/commands.md](docs/commands.md).

## Why not `du`

| Case on APFS | `du` says | True value |
|---|---|---|
| 64 MB file with 10 clones, in one directory | 704 MB | 64 MB come back |
| One clone of that set | 64 MB | 0 bytes come back |
| Directory with 1 of 4 hard-link names | 8 MB | 0 bytes come back |
| Two clones, 4 MB changed in one, both deleted | 32 MB | 20 MB come back |

`chonkmap` reads the physical block addresses of files that can share blocks. Blocks with the same
address are the same blocks. A block comes back only when all its owners are deleted.

## Agent skill

`SKILL.md` tells a coding agent when and how to use the tool (rank by `reclaimable`, use
`batch`, no full-volume scan or delete without the user's OK). Add it with
`npx skills add alexsorokoletov/chonkmap`.

## Install

Apple silicon, macOS:

```
brew install alexsorokoletov/tap/chonkmap
```

A prebuilt binary is also attached to each
[GitHub release](https://github.com/alexsorokoletov/chonkmap/releases). Or build from source
(a recent stable Rust):

```
cargo install --path .         # or: ./scripts/install.sh (installs in ~/.local/bin)
```

## More

- [Commands, output format, sizes, shared blocks](docs/commands.md)
- [Kept scans and cache age](docs/kept-scans.md)
- [Duplicates](docs/dupes.md)
- [Recent changes](docs/recent.md)
- [Load on the machine](docs/load.md)
- [Specification](docs/design/SPEC.md)
- [Report: measured numbers and limits](docs/design/REPORT.md)
- [`dupes`: design and costs](docs/design/DUPES.md)
- [Spike results: what the kernel returns](docs/design/spike-results.md)
- [Apple reference links](docs/apple/README.md)
- [Development: setup, version, tests, release](DEVELOPMENT.md)

chonkmap was called `apfs-du` before version 0.2. The old command name still works, and the
old `APFS_DU_*` environment variables are still read.

Copyright © 2026 Alex Sorokoletov. [MIT License](LICENSE).
