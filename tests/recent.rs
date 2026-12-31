//! Tests for `recent`: directories that got data since a point in time, from the change log.
//! The files are made here, before and after that time; the expected numbers come from how
//! they are made. Only this small directory is read.
use serde_json::Value;
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_chonkmap");
const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/target/recfx");
const MB: usize = 1 << 20;

/// Bytes that do not compress and do not repeat.
fn data(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
    let mut v = Vec::with_capacity(len + 8);
    while v.len() < len { x ^= x << 13; x ^= x >> 7; x ^= x << 17; v.extend_from_slice(&x.to_le_bytes()); }
    v.truncate(len);
    v
}

fn sh(script: &str) { assert!(Command::new("/bin/bash").args(["-euo", "pipefail", "-c", script]).current_dir(DIR).status().unwrap().success(), "script failed: {script}"); }
fn run(args: &[&str]) -> Output { Command::new(BIN).arg("recent").args(args).arg("--json").current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap() }

/// Makes the files one time and runs `recent` one time. The time asked for is between the two sets.
fn result() -> &'static Value {
    static S: OnceLock<Value> = OnceLock::new();
    S.get_or_init(|| {
        let _ = std::fs::remove_dir_all(DIR);
        for d in ["new/deep", "old", "clone-of-old", "clones", "links", "changed", "unpacked", "moved", "src/tree"] { std::fs::create_dir_all(format!("{DIR}/{d}")).unwrap(); }
        let w = |p: &str, seed: u64, mb: usize| std::fs::write(format!("{DIR}/{p}"), data(seed, mb * MB)).unwrap();
        for (i, p) in ["old/a.bin", "clone-of-old/a.bin", "changed/a.bin", "src/tree/a.bin", "src/b.bin"].iter().enumerate() { w(p, i as u64 + 1, 4); }
        // An archive and a file with old dates, as a download or a backup has them.
        sh("touch -t 202001010000 src/tree/a.bin && tar cf src/tree.tar -C src tree");
        std::thread::sleep(Duration::from_secs(3));
        let between = Instant::now();
        std::thread::sleep(Duration::from_secs(3));
        w("new/a.bin", 10, 3);
        w("new/deep/b.bin", 11, 2);
        w("clones/a.bin", 12, 4);
        w("links/a.bin", 13, 4);
        sh("cp -c clone-of-old/a.bin clone-of-old/b.bin
            cp -c clones/a.bin clones/b.bin; cp -c clones/a.bin clones/c.bin
            ln links/a.bin links/b.bin
            printf x | dd of=changed/a.bin bs=1 seek=100 conv=notrunc 2>/dev/null
            tar xf src/tree.tar -C unpacked
            mv src/b.bin moved/b.bin
            echo gone > old/gone.txt; rm old/gone.txt; sync");
        let out = run(&[DIR, "--since", &between.elapsed().as_secs().to_string(), "-n", "100"]);
        let t = String::from_utf8_lossy(&out.stdout);
        let v: Value = serde_json::from_str(&t).unwrap_or_else(|e| panic!("{e}: {t}"));
        assert!(out.status.code() == Some(0) && v["complete"] == true, "{v}");
        v
    })
}

/// (new, changed, files) of all rows at or below a directory. The block count of a file can be
/// a little more than its length, so the bytes are rounded to MB.
fn sum(sub: &str) -> (u64, u64, u64) {
    let v = result();
    let dir = format!("{DIR}/{sub}");
    let rows: Vec<&Value> = v["items"].as_array().unwrap().iter().filter(|r| { let p = r["path"].as_str().unwrap(); p == dir || p.starts_with(&format!("{dir}/")) }).collect();
    let n = |k: &str| rows.iter().map(|r| r[k].as_u64().unwrap()).sum::<u64>();
    let mb = |b: u64| (b + MB as u64 / 2) / MB as u64;
    (mb(n("new")), mb(n("changed")), n("files"))
}

#[test]
fn new_files_are_found_at_each_level() { assert_eq!(sum("new"), (5, 0, 2)); }

#[test]
fn an_old_file_is_not_in_the_result() {
    // Its directory is in the log: a file was made there and deleted.
    assert_eq!(sum("old"), (0, 0, 0));
}

#[test]
fn a_new_clone_of_an_old_file_adds_no_bytes() { let s = sum("clone-of-old"); assert!(s.0 == 0 && s.1 == 0, "{s:?}"); }

#[test]
fn new_clones_and_hard_links_count_one_time() {
    assert_eq!(sum("clones"), (4, 0, 3));
    assert_eq!(sum("links"), (4, 0, 1));
}

#[test]
fn a_changed_old_file_is_not_new() { assert_eq!(sum("changed"), (0, 4, 1)); }

#[test]
fn unpacked_files_with_old_dates_are_new() { assert_eq!(sum("unpacked"), (4, 0, 1)); }

#[test]
fn a_moved_old_file_is_not_new() { assert_eq!(sum("moved"), (0, 4, 1)); }

#[test]
fn rows_and_rest_are_the_total() {
    let v = result();
    for k in ["new", "changed", "files"] {
        let rows: u64 = v["items"].as_array().unwrap().iter().map(|r| r[k].as_u64().unwrap()).sum();
        assert_eq!(rows + v["rest"][k].as_u64().unwrap(), v[k].as_u64().unwrap(), "{k}: {v}");
    }
}

#[test]
fn wrong_arguments_are_errors() {
    for (args, code) in [(&[DIR, "--since", "0"][..], 2), (&[DIR, "--since", "never"], 2), (&[DIR, DIR], 2), (&[DIR, "--keep"], 2), (&["/no/such/dir"], 1)] {
        let out = run(args);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(out.status.code() == Some(code) && v["error"].is_string(), "{args:?}: {v}");
    }
}
