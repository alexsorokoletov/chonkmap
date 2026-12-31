# Commands and output

Back to the [README](../README.md). Other guides: [kept scans](kept-scans.md), [duplicates](dupes.md), [recent changes](recent.md), [load on the machine](load.md).

## Commands

```
chonkmap top ~/Library -n 15    # 15 largest items that do not overlap (scans, answers from memory)
chonkmap scan ~ --keep          # save the scan (24 h): the queries below then answer in milliseconds
chonkmap scan / --keep          # full disk: exact values, minutes of work
chonkmap tree ~/Library --depth 2
chonkmap explain ~/Library/Caches
chonkmap explain build-a build-b   # the bytes that the two free when both are deleted
chonkmap diff                   # what changed between the last two kept scans
chonkmap dupes ~/Downloads      # files with equal content that are real copies (reads file contents)
chonkmap recent --since 6h      # which directories got data in the last 6 hours (no scan)
chonkmap batch ~/proj -- top . -n 5 -- explain a b -- tree src   # many questions, one scan, no file
chonkmap clean                  # delete the kept scans in the current directory
chonkmap volume                 # container, snapshots, and the gap the scan cannot explain
chonkmap --help                 # the full interface; sufficient for an agent
```

With a kept scan (about 13 MB for a 5.6M-entry volume), `top`, `tree`, `explain` and `diff` answer
in milliseconds.

## Output format

JSON when an agent or a pipe reads the output; text when a person runs the tool in a terminal.
Force one with `--json`, `--text`, `--format json|text` or `CHONKMAP_FORMAT`.

## Sizes

- `reclaimable`: bytes that come back if you delete the item. Use this number.
- `reclaimable_max`: upper limit, when the value is a range.
- `allocated`: the same as `du`.
- `logical`: apparent size.
- `shared_outside`: bytes also used by clones or hard links outside the item.

Values are exact for a scan of a full volume. A scan of one directory cannot see clone partners
outside it, so it can give a range.

## Shared blocks

`explain PATH` lists the items that use the same blocks (`shared_with`). `explain PATH1 PATH2 ...`
gives the bytes that the set frees when all of it is deleted (`together`). `explain DIR` also
lists the groups of items below DIR that share blocks with each other (`shared_inside`): a group
frees its bytes when all its items are deleted. The cache holds one
record for each group of items that share blocks; a full disk with 500,000 clone files adds a
few megabytes.
