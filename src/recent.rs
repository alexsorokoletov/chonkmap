//! `recent`: which directories got data since a point in time, without a scan.
//! macOS keeps a log of the directories that change (FSEvents). This command reads the log from
//! that time on and then reads only those directories (docs/recent.md).
use crate::query::esc;
use crate::sys;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

pub struct Options { pub since_s: u64, pub limit: usize, /// Most time for the log. A busy volume writes millions of events in an hour.
    pub max_log: Duration, /// Most directories to read below the gaps of the log.
    pub max_walk: usize }

/// Bytes of a directory: in files made since then, and in older files changed since then.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Sum { pub new: u64, pub changed: u64, pub files: u64 }

impl Sum {
    fn add(&mut self, o: Sum) { self.new += o.new; self.changed += o.changed; self.files += o.files; }
    fn bytes(&self) -> u64 { self.new + self.changed }
}

/// The FSEvents calls. The framework is loaded only for this command: linked in, it would
/// add its start time and memory to each query.
mod events {
    use super::*;
    pub type Ref = *mut c_void;
    pub type Callback = extern "C" fn(Ref, *mut c_void, usize, *const *const c_char, *const u32, *const u64);
    #[repr(C)]
    pub struct Context { pub version: isize, pub info: *mut c_void, pub retain: Ref, pub release: Ref, pub describe: Ref }
    extern "C" {
        pub fn dispatch_queue_create(label: *const c_char, attr: Ref) -> Ref;
        pub fn dispatch_sync_f(q: Ref, ctx: Ref, f: extern "C" fn(Ref));
        pub fn dispatch_release(q: Ref);
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        pub fn CFStringCreateWithFileSystemRepresentation(alloc: Ref, s: *const c_char) -> Ref;
        pub fn CFArrayCreate(alloc: Ref, values: *const Ref, n: isize, callbacks: *const c_void) -> Ref;
        pub fn CFRelease(o: Ref);
        pub static kCFTypeArrayCallBacks: c_void;
    }
    pub const MUST_SCAN_SUBDIRS: u32 = 0x1;
    pub const HISTORY_DONE: u32 = 0x10;

    macro_rules! api { ($($name:ident: $t:ty = $sym:literal;)*) => {
        pub struct Api { $(pub $name: $t),* }
        impl Api {
            pub fn load() -> Option<Api> {
                let lib = unsafe { libc::dlopen(c"/System/Library/Frameworks/CoreServices.framework/CoreServices".as_ptr(), libc::RTLD_LAZY) };
                if lib.is_null() { return None; }
                $(let $name = { let p = unsafe { libc::dlsym(lib, $sym.as_ptr()) }; if p.is_null() { return None; } unsafe { std::mem::transmute::<*mut c_void, $t>(p) } };)*
                Some(Api { $($name),* })
            }
        }
    } }
    api! {
        last_id_before: unsafe extern "C" fn(i32, f64) -> u64 = c"FSEventsGetLastEventIdForDeviceBeforeTime";
        create: unsafe extern "C" fn(Ref, Callback, *const Context, Ref, u64, f64, u32) -> Ref = c"FSEventStreamCreate";
        set_queue: unsafe extern "C" fn(Ref, Ref) = c"FSEventStreamSetDispatchQueue";
        start: unsafe extern "C" fn(Ref) -> u8 = c"FSEventStreamStart";
        flush: unsafe extern "C" fn(Ref) = c"FSEventStreamFlushSync";
        stop: unsafe extern "C" fn(Ref) = c"FSEventStreamStop";
        invalidate: unsafe extern "C" fn(Ref) = c"FSEventStreamInvalidate";
        release: unsafe extern "C" fn(Ref) = c"FSEventStreamRelease";
    }
}

enum Event { Dir(Vec<u8>), /// The log lost the events below this directory: all of it can be changed.
    Gap(Vec<u8>), Done }

extern "C" fn on_events(_: events::Ref, info: *mut c_void, n: usize, paths: *const *const c_char, flags: *const u32, _: *const u64) {
    let tx = unsafe { &*(info as *const Sender<Event>) };
    for i in 0..n {
        let (f, p) = unsafe { (*flags.add(i), CStr::from_ptr(*paths.add(i)).to_bytes()) };
        let p = || p.strip_suffix(b"/").unwrap_or(p).to_vec();
        let _ = tx.send(if f & events::HISTORY_DONE != 0 { Event::Done } else if f & events::MUST_SCAN_SUBDIRS != 0 { Event::Gap(p()) } else { Event::Dir(p()) });
    }
}

struct Log { dirs: HashSet<Vec<u8>>, gaps: Vec<Vec<u8>>, /// False: the time limit came before the end of the log.
    whole: bool }

extern "C" fn nothing(_: events::Ref) {}

/// The directories below `root` that changed since `since` (seconds since 1970).
/// `dev`: the volume that has the log.
fn read_log(dev: i32, root: &[u8], since: i64, max: Duration) -> Result<Log, String> {
    let api = events::Api::load().ok_or("cannot load the CoreServices framework")?;
    let c = CString::new(root).map_err(|_| "bad path")?;
    // This call takes seconds since 1970. (Its type, CFAbsoluteTime, says seconds since 2001.)
    let id = unsafe { (api.last_id_before)(dev, since as f64) };
    if id == 0 { return Err("the change log of this volume does not go back that far. Give a shorter --since".into()); }
    let (tx, rx) = channel();
    let tx = Box::new(tx);
    let mut log = Log { dirs: HashSet::new(), gaps: Vec::new(), whole: false };
    unsafe {
        let s = events::CFStringCreateWithFileSystemRepresentation(std::ptr::null_mut(), c.as_ptr());
        if s.is_null() { return Err("bad path".into()); }
        let paths = events::CFArrayCreate(std::ptr::null_mut(), &s, 1, &raw const events::kCFTypeArrayCallBacks);
        let ctx = events::Context { version: 0, info: &*tx as *const Sender<Event> as *mut c_void, retain: std::ptr::null_mut(), release: std::ptr::null_mut(), describe: std::ptr::null_mut() };
        let stream = (api.create)(std::ptr::null_mut(), on_events, &ctx, paths, id, 0.0, 0);
        events::CFRelease(paths);
        events::CFRelease(s);
        if stream.is_null() { return Err("cannot open the change log".into()); }
        let q = events::dispatch_queue_create(c"chonkmap.recent".as_ptr(), std::ptr::null_mut());
        (api.set_queue)(stream, q);
        let started = (api.start)(stream) != 0;
        let end = Instant::now() + max;
        let mut take = |e: Event| match e { Event::Dir(p) => { log.dirs.insert(p); } Event::Gap(p) => log.gaps.push(p), Event::Done => {} };
        while started {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Event::Done) => { log.whole = true; break; }
                Ok(e) => take(e),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
        // Changes of the last moments are not in the log yet: ask for them.
        if log.whole { (api.flush)(stream); }
        if started { (api.stop)(stream); }
        (api.invalidate)(stream);
        (api.release)(stream);
        // A callback can still run: wait for it before `tx` goes away.
        events::dispatch_sync_f(q, std::ptr::null_mut(), nothing);
        events::dispatch_release(q);
        while let Ok(e) = rx.try_recv() { take(e); }
        if !started { return Err("cannot read the change log".into()); }
    }
    Ok(log)
}

fn below(p: &[u8], root: &[u8]) -> bool { root == b"/" || p == root || (p.starts_with(root) && p.get(root.len()) == Some(&b'/')) }

/// One changed file.
struct File { dir: usize, id: u64, alloc: u64, /// Bytes that no other file uses.
    own: u64, /// Number of files with exactly these blocks, and the key of that set. 0 = no such set.
    clones: u32, clone_key: u64, born: bool, touched: bool }

/// This bit is in the number of each file of the sealed system volume. It looks like one volume
/// with the Data volume, and its files do not change.
const SYSTEM_FILE: u64 = 0x0800_0000_0000_0000;

/// The files of the directories read so far. `last_old`: the highest number of a file that did
/// not change since then, so each file made since then has a higher one.
#[derive(Default)]
struct Found { files: Vec<File>, last_old: u64 }

/// Reads one directory of the volume `dev`. Calls `sub` with the name of each directory in it.
fn read_dir(path: &[u8], dir: usize, dev: i32, since: i64, buf: &mut [u8], out: &mut Found, mut sub: impl FnMut(&[u8])) -> Result<(), i32> {
    let c = CString::new(path).map_err(|_| libc::EINVAL)?;
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 { return Err(sys::errno()); }
    // The log also has directories of other volumes (disk images). Their file numbers are not in the same order.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut st) } != 0 || st.st_dev != dev { unsafe { libc::close(fd); } return Ok(()); }
    let r = loop {
        let n = match sys::read_dir_attrs(fd, buf, &sys::TIME_ATTRS) { Ok(0) => break Ok(()), Ok(n) => n, Err(e) => break Err(e) };
        let mut p = 0;
        for _ in 0..n {
            let (e, len) = sys::parse_entry(buf, p);
            p += len;
            if e.typ == sys::VDIR { if e.mount & 0x3 == 0 && e.flags & sys::SF_DATALESS == 0 { sub(e.name); } continue; }
            // The attribute change time moves with each kind of change, and nothing sets it back.
            if e.typ != sys::VREG || e.fileid & SYSTEM_FILE != 0 { continue; }
            if e.changed < since { out.last_old = out.last_old.max(e.fileid); continue; }
            if e.alloc == 0 { continue; }
            let share = e.ext & sys::EF_MAY_SHARE_BLOCKS != 0 || e.refcnt > 1;
            let whole = share && e.refcnt > 1 && e.ext & sys::EF_SHARES_ALL_BLOCKS != 0;
            let mut own = if whole { 0 } else { e.alloc };
            // The read of the private size is slow, so only for files where it matters.
            if share && !whole && e.alloc >= 64 << 10 {
                let full = [path, b"/", e.name].concat();
                let mut one = vec![0u8; 4096];
                own = match sys::stat_one(&full, &mut one) { Ok(()) => sys::parse_entry(&one, 0).0.private.min(e.alloc), Err(_) => 0 };
            }
            out.files.push(File { dir, id: e.fileid, alloc: e.alloc, own, clones: if whole { e.refcnt } else { 0 }, clone_key: e.cloneid, born: e.born >= since, touched: e.modified >= since || e.added >= since });
        }
    };
    unsafe { libc::close(fd); }
    r
}

/// Reads directories, each one time.
struct Reader { dev: i32, since: i64, buf: Vec<u8>, found: Found, /// The directories read. `File::dir` is an index into it.
    read: Vec<Vec<u8>>, done: HashSet<Vec<u8>>, not_read: u64 }

impl Reader {
    fn new(dev: i32, since: i64) -> Reader { Reader { dev, since, buf: vec![0u8; 256 << 10], found: Found::default(), read: Vec::new(), done: HashSet::new(), not_read: 0 } }

    fn one(&mut self, d: &[u8], sub: impl FnMut(&[u8])) {
        if !self.done.insert(d.to_vec()) { return; }
        let r = read_dir(d, self.read.len(), self.dev, self.since, &mut self.buf, &mut self.found, sub);
        // A directory that is gone is no error: the log also has the deleted ones.
        if r.is_err_and(|e| e != libc::ENOENT && e != libc::ENOTDIR && e != libc::ELOOP) { self.not_read += 1; }
        self.read.push(d.to_vec());
    }

    /// Reads `top` and all below it, at most `left` directories. False: there are more.
    fn walk(&mut self, top: &[u8], left: &mut usize) -> bool {
        let mut todo = vec![top.to_vec()];
        while let Some(d) = todo.pop() {
            if self.done.contains(&d) { continue; }
            if *left == 0 { return false; }
            *left -= 1;
            self.one(&d, |name| todo.push([if d == b"/" { b"" } else { &d[..] }, b"/", name].concat()));
        }
        true
    }
}

/// The sums of each directory. APFS gives file numbers in rising order and uses none again, so
/// a file is new when its number is not below that of a file that was born since then.
/// Dates alone are wrong in two ways: tar, cp -p and rsync give new files the old dates of the
/// original, and a program can set a new birth date on an old file. Such a file has a number
/// below `last_old`.
fn sums(found: &Found, dirs: usize) -> Vec<Sum> {
    let files = &found.files;
    let first_new = files.iter().filter(|f| f.born && f.id > found.last_old).map(|f| f.id).min();
    // With no such file, all are old: a file that came into its directory can be a moved one.
    let is_new = |f: &File| first_new.is_some_and(|n| f.id >= n);
    let mut sum = vec![Sum::default(); dirs];
    let (mut seen, mut sets): (HashSet<u64>, HashMap<u64, u32>) = Default::default();
    for f in files {
        if !seen.insert(f.id) { continue; } // one more hard link of the same file
        let s = if is_new(f) {
            let mut b = f.own;
            if f.clones > 0 {
                // All the clones are new: the data is new, and it is on the disk one time.
                // Some are older: the data is older.
                let k = sets.entry(f.clone_key).or_default();
                *k += 1;
                if *k == f.clones { b += f.alloc - f.own; }
            }
            Sum { new: b, changed: 0, files: 1 }
        } else if f.touched { Sum { new: 0, changed: f.own, files: 1 } } else { continue };
        sum[f.dir].add(s);
    }
    sum
}

/// One row: a directory with all below it, or ("dir/*") only the files directly in it.
#[derive(PartialEq, Debug)]
struct Row { path: Vec<u8>, only_files: bool, sum: Sum }

/// Splits `root` until no directory with subdirectories has more than total/limit bytes.
/// The rows do not overlap. The rows and the rest together are the total.
fn group(root: &[u8], own: &[(Vec<u8>, Sum)], limit: usize) -> (Vec<Row>, Sum, Sum) {
    let mut total: HashMap<&[u8], Sum> = HashMap::new();
    let mut kids: HashMap<&[u8], HashSet<&[u8]>> = HashMap::new();
    let mut direct: HashMap<&[u8], Sum> = HashMap::new();
    for (p, s) in own {
        direct.entry(p).or_default().add(*s);
        let mut p = &p[..];
        loop {
            total.entry(p).or_default().add(*s);
            if p.len() <= root.len() { break; }
            let up = &p[..p.iter().rposition(|&b| b == b'/').unwrap_or(0).max(1)];
            kids.entry(up).or_default().insert(p);
            p = up;
        }
    }
    let all = total.get(root).copied().unwrap_or_default();
    let max = all.bytes() / limit as u64;
    let mut rows = Vec::new();
    let mut todo = vec![root];
    while let Some(p) = todo.pop() {
        let Some(&s) = total.get(p) else { continue };
        match kids.get(p) {
            Some(k) if s.bytes() > max => {
                todo.extend(k.iter().copied());
                if let Some(&d) = direct.get(p).filter(|d| d.files > 0) { rows.push(Row { path: p.to_vec(), only_files: true, sum: d }); }
            }
            _ => rows.push(Row { path: p.to_vec(), only_files: false, sum: s }),
        }
    }
    rows.retain(|r| r.sum.files > 0);
    rows.sort_by(|a, b| b.sum.bytes().cmp(&a.sum.bytes()).then_with(|| a.path.cmp(&b.path)));
    let mut rest = Sum::default();
    for r in rows.iter().skip(limit) { rest.add(r.sum); }
    rows.truncate(limit);
    (rows, rest, all)
}

fn json(s: &Sum) -> String { format!("\"new\":{},\"changed\":{},\"files\":{}", s.new, s.changed, s.files) }

/// `root`: the directory. `log_root`: the same directory as the log names it ("/" for the Data volume).
/// Returns the result and whether it is complete.
pub fn recent(root: &[u8], log_root: &[u8], o: &Options) -> Result<(String, bool), String> {
    sys::set_qos(false);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let since = now - o.since_s as i64;
    let t0 = Instant::now();
    let disk = CString::new(root).map_err(|_| "bad path")?;
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::stat(disk.as_ptr(), &mut st) } != 0 { return Err(format!("cannot read {}: {}", String::from_utf8_lossy(root), sys::errno_text(sys::errno()))); }
    let dev = st.st_dev;
    let log = read_log(dev, log_root, since, o.max_log)?;
    let log_ms = t0.elapsed().as_millis();
    let t1 = Instant::now();
    let mut r = Reader::new(dev, since);
    let mut left = o.max_walk;
    let mut gaps_read = true;
    for g in &log.gaps {
        // A gap above the directory: all of the directory can be changed.
        let top = if below(g, log_root) { g } else if below(log_root, g) { log_root } else { continue };
        gaps_read &= r.walk(top, &mut left);
    }
    for d in &log.dirs { if below(d, log_root) { r.one(d, |_| {}); } }
    let Reader { found, read, not_read, .. } = r;
    let count = read.len();
    let own: Vec<(Vec<u8>, Sum)> = read.into_iter().zip(sums(&found, count)).filter(|(_, s)| s.files > 0).collect();
    let (rows, rest, all) = group(log_root, &own, o.limit);
    let items: Vec<String> = rows.iter().map(|r| {
        let p = String::from_utf8_lossy(&r.path);
        format!("{{\"path\":{},\"kind\":\"{}\",{}}}", esc(&if r.only_files { format!("{}/*", p.trim_end_matches('/')) } else { p.into_owned() }), if r.only_files { "files" } else { "dir" }, json(&r.sum))
    }).collect();
    let mut notes = vec!["new: bytes of files made since then that no older file shares. changed: bytes of older files that were written since then or moved here. One changed byte counts the full file, so changed is an upper limit, not growth. Files that were made and deleted since then are not in the result."];
    if !log.whole { notes.push("The log was too long to read in the time limit: the newest changes are missing. Give a shorter --since."); }
    if !gaps_read { notes.push("The log has gaps with too many directories below them to read: changes there can be missing. Give a DIR further down."); }
    if not_read > 0 { notes.push("dirs_not_read: directories that could not be read. Give the terminal Full Disk Access."); }
    let complete = log.whole && gaps_read && not_read == 0;
    Ok((format!("{{\"schema\":1,\"command\":\"recent\",\"path\":{},\"since_s\":{},\"complete\":{},{},\"dirs_read\":{count},\"dirs_not_read\":{not_read},\"log_ms\":{log_ms},\"read_ms\":{},\"items\":[{}],\"rest\":{{{}}},\"notes\":[{}]}}",
        esc(&String::from_utf8_lossy(root)), o.since_s, complete, json(&all), t1.elapsed().as_millis(),
        if items.is_empty() { String::new() } else { format!("\n{}\n", items.join(",\n")) }, json(&rest), notes.iter().map(|x| esc(x)).collect::<Vec<_>>().join(",")), complete))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(id: u64, own: u64, born: bool, touched: bool) -> File { File { dir: 0, id, alloc: 100, own, clones: 0, clone_key: 0, born, touched } }
    fn sum_after(last_old: u64, files: Vec<File>) -> (u64, u64, u64) { let s = sums(&Found { files, last_old }, 1)[0]; (s.new, s.changed, s.files) }
    fn sum(files: Vec<File>) -> (u64, u64, u64) { sum_after(0, files) }
    #[test]
    fn a_file_number_above_a_new_file_is_new_in_spite_of_old_dates() {
        assert_eq!(sum(vec![file(50, 100, true, true), file(51, 100, false, true), file(9, 100, false, true), file(8, 100, false, false)]), (200, 100, 3));
        // No new file to compare with: a file that came here can be a moved one.
        assert_eq!(sum(vec![file(51, 100, false, true)]), (0, 100, 1));
    }
    #[test]
    fn an_old_file_with_a_new_birth_date_does_not_make_other_files_new() {
        // 5 says that it is new, but file 40 is older than the time asked for.
        assert_eq!(sum_after(40, vec![file(5, 100, true, true), file(20, 100, false, true), file(50, 100, true, true)]), (100, 200, 3));
    }
    #[test]
    fn hard_links_and_clones_count_one_time() {
        assert_eq!(sum(vec![file(5, 100, true, true), file(5, 100, true, true)]), (100, 0, 1));
        let clone = |id, born, clones| File { clones, clone_key: 7, ..file(id, 0, born, true) };
        assert_eq!(sum(vec![clone(5, true, 2), clone(6, true, 2)]), (100, 0, 2)); // the data is new
        assert_eq!(sum(vec![clone(5, true, 2)]), (0, 0, 1)); // the other clone is older
    }
    #[test]
    fn a_gap_of_the_log_is_read_with_all_below_it_up_to_the_limit() {
        let top = concat!(env!("CARGO_MANIFEST_DIR"), "/target/recgap");
        let _ = std::fs::remove_dir_all(top);
        std::fs::create_dir_all(format!("{top}/a/b")).unwrap();
        for f in ["1", "a/2", "a/b/3"] { std::fs::write(format!("{top}/{f}"), [7u8; 5000]).unwrap(); }
        let dev = std::os::unix::fs::MetadataExt::dev(&std::fs::metadata(top).unwrap()) as i32;
        let walk = |limit: usize| { let mut r = Reader::new(dev, 0); let mut left = limit; (r.walk(top.as_bytes(), &mut left), r.read.len(), r.found.files.len()) };
        assert_eq!(walk(3), (true, 3, 3));
        assert_eq!(walk(2), (false, 2, 2));
        // The limit is for all gaps together, and a gap in a gap is not read again.
        let (mut r, mut left) = (Reader::new(dev, 0), 3);
        assert!(r.walk(format!("{top}/a").as_bytes(), &mut left) && left == 1);
        assert!(r.walk(top.as_bytes(), &mut left) && left == 0 && r.found.files.len() == 3);
        let mut other = Reader::new(dev + 1, 0); // the directory is on a different volume
        assert!(other.walk(top.as_bytes(), &mut 9) && other.found.files.is_empty());
    }
    #[test]
    fn rows_do_not_overlap_and_add_up() {
        let s = |n| Sum { new: n, changed: 0, files: 1 };
        let own: Vec<(Vec<u8>, Sum)> = [("/r/a/x", 40), ("/r/a/y", 40), ("/r/a", 30), ("/r/b/c/d", 9), ("/r/b/c", 1)].iter().map(|(p, n)| (p.as_bytes().to_vec(), s(*n))).collect();
        let (rows, rest, all) = group(b"/r", &own, 4);
        let got: Vec<(String, bool, u64)> = rows.iter().map(|r| (String::from_utf8(r.path.clone()).unwrap(), r.only_files, r.sum.new)).collect();
        assert_eq!(got, [("/r/a/x".into(), false, 40), ("/r/a/y".into(), false, 40), ("/r/a".into(), true, 30), ("/r/b".into(), false, 10)]);
        assert_eq!((rest.new, all.new), (0, 120));
        let (rows, rest, _) = group(b"/r", &own, 1);
        assert_eq!((rows.len(), rows[0].sum.new + rest.new), (1, 120));
        assert_eq!(group(b"/", &own, 1).2.new, 120);
    }
}
