# Recent changes

Back to the [README](../README.md).

`recent [DIR]` answers "what just filled the disk?" without a scan. macOS keeps a log of the
directories that change (FSEvents). `recent` reads the log from `--since` on (default 1 hour),
and then reads only the directories in it. With no DIR it looks at the full disk.

```
chonkmap recent --since 6h          # the full disk
chonkmap recent ~/Library -n 20     # one directory, the last hour
```

## The numbers

- `new`: bytes of files made since then. Blocks that an older file also uses are not in it, so
  a new clone of an old file adds 0. New clones of a new file, and hard links, count one time.
- `changed`: bytes of older files that were written or moved here since then. The log does not
  tell how much of a file changed, so the full file counts. This is an upper limit, not growth.
- Rows do not overlap. `dir/*` is only the files directly in `dir`. The rows and `rest`
  together are the total.

A file is new when its file number is higher than that of all files that did not change since
then, and not lower than that of a file with a birth date after that time. APFS gives the
numbers in rising order. Dates alone are not enough: `tar`, `cp -p` and `rsync` give new files
the old dates of the original. If a directory has no file to compare with, such a file is in
`changed`.

## Limits

- Files that were made and deleted since then are not in the result.
- Space that became used without a change to a file (a snapshot that holds deleted blocks) is
  not in the result. Use `volume` for that.
- When a directory is moved, the old files in it are not in the result.
- `complete` is false, with exit code 3, when the gaps of the log have more than 60,000
  directories below them, when the log takes more than 2 minutes to read, or when a directory
  cannot be read. The numbers are then a lower limit for what the log has. A shorter `--since`
  is the remedy for a long log.
- Time depends on how busy the disk was, not on how many files it has.
