//! Compressed images, the way GNU tar does it: gzip and xz (and any
//! -I PROG) are external filters, run as `PROG` to compress and
//! `PROG -d` to decompress. zip and 7z are archives: the image is one
//! member, read and written with the zip/unzip and 7-Zip programs.
//!
//! HFS needs random access, so a decompressed image is kept in memory
//! and handed to the reader by path (see open()).

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Method {
    Gzip,
    Xz,
    Zip,
    SevenZip,
    /// -I / --use-compress-program: a command line, split on spaces.
    Program(String),
}

impl Method {
    pub fn name(&self) -> &str {
        match self {
            Method::Gzip => "gzip",
            Method::Xz => "xz",
            Method::Zip => "zip",
            Method::SevenZip => "7z",
            Method::Program(p) => p,
        }
    }
}

const SUFFIXES: [(&str, Method); 4] =
    [(".gz", Method::Gzip), (".xz", Method::Xz), (".zip", Method::Zip), (".7z", Method::SevenZip)];

/// By file name (tar -a): .gz, .xz, .zip, .7z.
pub fn by_suffix(path: &str) -> Option<Method> {
    let low = path.to_ascii_lowercase();
    SUFFIXES.iter().find(|(s, _)| low.ends_with(s)).map(|(_, m)| m.clone())
}

/// PATH without a compression suffix: "Disk.image.gz" -> "Disk.image".
pub fn strip_suffix(path: &[u8]) -> &[u8] {
    let low = path.to_ascii_lowercase();
    for (s, _) in SUFFIXES.iter() {
        if low.ends_with(s.as_bytes()) && path.len() > s.len() {
            return &path[..path.len() - s.len()];
        }
    }
    path
}

/// By the first bytes, as tar does when it reads an archive.
pub fn detect(path: &str) -> Option<Method> {
    let mut h = [0u8; 6];
    let n = File::open(path).and_then(|mut f| f.read(&mut h)).ok()?;
    let h = &h[..n];
    if h.starts_with(&[0x1F, 0x8B]) {
        Some(Method::Gzip)
    } else if h.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0]) {
        Some(Method::Xz)
    } else if h.starts_with(b"PK\x03\x04") {
        Some(Method::Zip)
    } else if h.starts_with(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]) {
        Some(Method::SevenZip)
    } else {
        None
    }
}

/// First of NAMES found as an executable on PATH.
pub fn find_program(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for n in names {
        for dir in std::env::split_paths(&path) {
            let p = dir.join(n);
            if is_exec(&p) {
                return Some(p);
            }
        }
    }
    None
}

fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

fn err(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::Other, msg)
}

fn need(names: &[&str], what: &str) -> io::Result<PathBuf> {
    find_program(names).ok_or_else(|| err(format!("{} needs {}, which is not installed", what, names.join(" or "))))
}

const SEVEN_ZIP: [&str; 4] = ["7zz", "7z", "7za", "7zr"];
/// 7zr reads only .7z, so it cannot stand in for unzip.
const SEVEN_ZIP_ANY: [&str; 3] = ["7zz", "7z", "7za"];

/// Splits a -I command line on spaces: program and its arguments.
fn split_cmd(cmd: &str) -> (String, Vec<String>) {
    let mut it = cmd.split_whitespace().map(|s| s.to_string());
    let prog = it.next().unwrap_or_default();
    (prog, it.collect())
}

fn run_capture(mut c: Command, what: &str) -> io::Result<Vec<u8>> {
    let out = c.stderr(Stdio::inherit()).output().map_err(|e| err(format!("{}: {}", what, e)))?;
    if !out.status.success() {
        return Err(err(format!("{} failed ({})", what, out.status)));
    }
    Ok(out.stdout)
}

// ---- reading -------------------------------------------------------

/// Decompresses PATH with METHOD. For zip and 7z, MEMBER picks the
/// image; without it the only file, else the first with a disk image
/// extension.
pub fn decompress(path: &str, method: &Method, member: Option<&str>) -> io::Result<Stored> {
    match method {
        Method::Gzip | Method::Xz | Method::Program(_) => {
            let (prog, mut args) = match method {
                Method::Gzip => ("gzip".to_string(), vec![]),
                Method::Xz => ("xz".to_string(), vec![]),
                Method::Program(p) => split_cmd(p),
                _ => unreachable!(),
            };
            let exe = need(&[prog.as_str()], method.name())?;
            args.push("-d".to_string());
            let mut c = Command::new(exe);
            c.args(&args).stdin(File::open(path)?);
            run_spill(c, &prog)
        }
        Method::Zip => {
            if let Some(unzip) = find_program(&["unzip"]) {
                let names = run_capture(
                    {
                        let mut c = Command::new(&unzip);
                        c.args(["-Z1", path]);
                        c
                    },
                    "unzip",
                )?;
                let list: Vec<String> = String::from_utf8_lossy(&names).lines().map(|s| s.to_string()).collect();
                let m = pick_member(&list, member, path)?;
                let mut c = Command::new(&unzip);
                // unzip takes member names as patterns: escape them.
                c.args(["-p", path, &escape_pattern(&m)]);
                run_spill(c, "unzip")
            } else {
                let sz = need(&SEVEN_ZIP_ANY, "reading a zip archive (unzip or 7-Zip)")?;
                seven_extract(&sz, path, member)
            }
        }
        Method::SevenZip => {
            let sz = need(&SEVEN_ZIP, "reading a 7z archive")?;
            seven_extract(&sz, path, member)
        }
    }
}

// ---- memory or disk ------------------------------------------------

/// Decompressed image: in memory, or in a deleted temporary file.
pub enum Stored {
    Mem(Vec<u8>),
    Disk(File),
}

/// Bytes the program may keep in memory: half of what the system has
/// free now (MemAvailable), or UNHFS_MEMORY (bytes, K, M or G suffix).
pub fn memory_limit() -> u64 {
    if let Ok(v) = std::env::var("UNHFS_MEMORY") {
        if let Some(n) = parse_size(&v) {
            return n;
        }
    }
    let avail = fs::read_to_string("/proc/meminfo").ok().and_then(|m| {
        m.lines()
            .find(|l| l.starts_with("MemAvailable:"))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|k| k.parse::<u64>().ok())
            .map(|k| k * 1024)
    });
    avail.map(|a| a / 2).unwrap_or(512 << 20)
}

pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let (num, mul) = match s.as_bytes().last()? {
        b'K' | b'k' => (&s[..s.len() - 1], 1u64 << 10),
        b'M' | b'm' => (&s[..s.len() - 1], 1 << 20),
        b'G' | b'g' => (&s[..s.len() - 1], 1 << 30),
        _ => (s, 1),
    };
    num.parse::<u64>().ok().map(|n| n * mul)
}

/// Filesystem type of the mount holding DIR (/proc/mounts, longest
/// matching mount point).
fn fs_type(dir: &Path) -> Option<String> {
    let dir = fs::canonicalize(dir).ok()?;
    let mounts = fs::read_to_string("/proc/mounts").ok()?;
    let mut best: Option<(usize, String)> = None;
    for l in mounts.lines() {
        let f: Vec<&str> = l.split(' ').collect();
        if f.len() < 3 {
            continue;
        }
        let mp = f[1].replace("\\040", " ");
        if dir.starts_with(&mp) && best.as_ref().map_or(true, |b| mp.len() > b.0) {
            best = Some((mp.len(), f[2].to_string()));
        }
    }
    best.map(|b| b.1)
}

/// A new temporary file on a real disk, already deleted: it lives only
/// as long as the handle. Tries $TMPDIR, the system temp folder and the
/// current folder, skipping RAM filesystems.
pub fn disk_temp() -> io::Result<File> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(t) = std::env::var_os("TMPDIR") {
        dirs.push(PathBuf::from(t));
    }
    dirs.push(std::env::temp_dir());
    dirs.push(PathBuf::from("."));
    for d in dirs {
        if matches!(fs_type(&d).as_deref(), Some("tmpfs" | "ramfs")) {
            continue;
        }
        for k in 0..100 {
            let p = d.join(format!(".unhfs-{}-{}", std::process::id(), k));
            match File::options().read(true).write(true).create_new(true).open(&p) {
                Ok(f) => {
                    let _ = fs::remove_file(&p);
                    return Ok(f);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => break,
            }
        }
    }
    Err(err("no folder on a disk for a temporary file (set TMPDIR)".into()))
}

/// Runs C and keeps its output: in memory up to memory_limit(), then
/// in a temporary file on disk.
fn run_spill(mut c: Command, what: &str) -> io::Result<Stored> {
    let limit = memory_limit();
    let mut child = c.stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().map_err(|e| err(format!("{}: {}", what, e)))?;
    let mut out = child.stdout.take().ok_or_else(|| err("no stdout".into()))?;
    let mut mem: Vec<u8> = Vec::new();
    let mut disk: Option<File> = None;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = out.read(&mut buf)?;
        if n == 0 {
            break;
        }
        match disk.as_mut() {
            Some(f) => f.write_all(&buf[..n])?,
            None => {
                mem.extend_from_slice(&buf[..n]);
                if mem.len() as u64 > limit {
                    let mut f = disk_temp()?;
                    f.write_all(&mem)?;
                    mem = Vec::new();
                    disk = Some(f);
                }
            }
        }
    }
    let st = child.wait()?;
    if !st.success() {
        return Err(err(format!("{} failed ({})", what, st)));
    }
    Ok(match disk {
        Some(mut f) => {
            f.flush()?;
            f.seek(SeekFrom::Start(0))?;
            Stored::Disk(f)
        }
        None => Stored::Mem(mem),
    })
}

fn escape_pattern(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '\\') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

fn seven_extract(sz: &Path, path: &str, member: Option<&str>) -> io::Result<Stored> {
    let listing = run_capture(
        {
            let mut c = Command::new(sz);
            c.args(["l", "-slt", "--", path]);
            c
        },
        "7z",
    )?;
    // Records after the "----------" line: "Path = X" ... "Attributes = D..." for folders.
    let text = String::from_utf8_lossy(&listing);
    let body = text.split_once("\n----------\n").map(|x| x.1).unwrap_or("");
    let mut files = Vec::new();
    for rec in body.split("\n\n") {
        let mut name = None;
        let mut dir = false;
        for line in rec.lines() {
            if let Some(v) = line.strip_prefix("Path = ") {
                name = Some(v.to_string());
            } else if line.starts_with("Folder = +") {
                dir = true;
            } else if let Some(v) = line.strip_prefix("Attributes = ") {
                dir |= v.starts_with('D');
            }
        }
        if let (Some(n), false) = (name, dir) {
            files.push(n);
        }
    }
    let m = pick_member(&files, member, path)?;
    let mut c = Command::new(sz);
    c.args(["x", "-so", "--", path, &m]);
    run_spill(c, "7z")
}

const IMAGE_EXTS: [&str; 11] = [".dsk", ".img", ".image", ".hfs", ".iso", ".toast", ".cdr", ".hda", ".hdv", ".dc42", ".raw"];

fn pick_member(files: &[String], member: Option<&str>, _archive: &str) -> io::Result<String> {
    let files: Vec<&String> = files.iter().filter(|f| !f.ends_with('/')).collect();
    if let Some(m) = member {
        return files
            .iter()
            .find(|f| f.as_str() == m)
            .map(|f| f.to_string())
            .ok_or_else(|| err(format!("no member {}", m)));
    }
    if files.len() == 1 {
        return Ok(files[0].clone());
    }
    files
        .iter()
        .find(|f| IMAGE_EXTS.iter().any(|e| f.to_ascii_lowercase().ends_with(e)))
        .map(|f| f.to_string())
        .ok_or_else(|| {
            let names: Vec<&str> = files.iter().map(|f| f.as_str()).collect();
            err(format!("which member is the image? Use --member NAME. Members: {}", names.join(", ")))
        })
}

// ---- writing -------------------------------------------------------

/// Writes DATA compressed with METHOD to OUT ("-" = standard output).
/// LEVEL 0-9 goes to the program in its own form; None = its default,
/// as tar leaves it. MEMBER names the image inside zip and 7z.
pub fn compress(data: &mut dyn Read, method: &Method, level: Option<u8>, out: &str, member: &str, mtime: i64) -> io::Result<()> {
    match method {
        Method::Gzip | Method::Xz | Method::Program(_) => {
            let (prog, mut args) = match method {
                Method::Gzip => ("gzip".to_string(), vec![]),
                Method::Xz => ("xz".to_string(), vec![]),
                Method::Program(p) => split_cmd(p),
                _ => unreachable!(),
            };
            let exe = need(&[prog.as_str()], method.name())?;
            if let Some(l) = level {
                args.push(format!("-{}", l));
            }
            let stdout = if out == "-" { Stdio::inherit() } else { Stdio::from(File::create(out)?) };
            let mut child = Command::new(exe).args(&args).stdin(Stdio::piped()).stdout(stdout).spawn()?;
            {
                let mut sin = child.stdin.take().ok_or_else(|| err("no stdin".into()))?;
                io::copy(data, &mut sin)?;
            }
            let st = child.wait()?;
            if !st.success() {
                return Err(err(format!("{} failed ({})", prog, st)));
            }
            Ok(())
        }
        Method::Zip | Method::SevenZip => archive(data, method, level, out, member, mtime),
    }
}

/// zip and 7z store a named file: write the image under MEMBER in a
/// private folder beside OUT (its date set to MTIME, so the archive is
/// the same every run), archive it, remove the folder.
fn archive(data: &mut dyn Read, method: &Method, level: Option<u8>, out: &str, member: &str, mtime: i64) -> io::Result<()> {
    let (exe, mut args): (PathBuf, Vec<String>) = match method {
        Method::Zip => (need(&["zip"], "zip")?, vec!["-q".into(), "-X".into()]),
        _ => (need(&SEVEN_ZIP, "7z")?, vec!["a".into(), "-bd".into(), "-bso0".into()]),
    };
    if let Some(l) = level {
        args.push(match method {
            Method::Zip => format!("-{}", l),
            _ => format!("-mx{}", l),
        });
    }
    if out == "-" && *method == Method::SevenZip {
        return Err(err("7z cannot write to standard output".into()));
    }
    let abs_out = if out == "-" {
        PathBuf::from("-")
    } else {
        let p = Path::new(out);
        let dir = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::canonicalize(dir)?.join(p.file_name().ok_or_else(|| err("bad output name".into()))?)
    };
    let base = if out == "-" { PathBuf::from(".") } else { abs_out.parent().unwrap().to_path_buf() };
    let tmp = base.join(format!(".tohfs-{}", std::process::id()));
    fs::create_dir(&tmp)?;
    let result = (|| -> io::Result<()> {
        let f = tmp.join(member);
        io::copy(data, &mut File::create(&f)?)?;
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(mtime.max(0) as u64);
        File::options().write(true).open(&f)?.set_modified(t)?;
        if out != "-" && abs_out.exists() {
            fs::remove_file(&abs_out)?; // a new archive, as tar -c makes
        }
        let mut c = Command::new(&exe);
        c.args(&args);
        if *method == Method::SevenZip {
            c.arg("--");
        }
        c.arg(&abs_out).arg(member).current_dir(&tmp);
        if out != "-" {
            c.stdout(Stdio::null());
        }
        let st = c.status()?;
        if !st.success() {
            return Err(err(format!("{} failed ({})", method.name(), st)));
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    result
}

// ---- the reader's view ---------------------------------------------

enum Held {
    Mem(Arc<Vec<u8>>),
    Disk(File),
}

fn store() -> &'static Mutex<HashMap<String, Held>> {
    static S: OnceLock<Mutex<HashMap<String, Held>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

/// From now on, opening PATH reads DATA instead of the file.
pub fn register(path: &str, data: Stored) {
    let h = match data {
        Stored::Mem(v) => Held::Mem(Arc::new(v)),
        Stored::Disk(f) => Held::Disk(f),
    };
    store().lock().unwrap().insert(path.to_string(), h);
}

/// An image as the reader sees it: the file, or its decompressed bytes.
pub enum Source {
    File(File),
    Mem(Cursor<ArcBytes>),
}

pub struct ArcBytes(Arc<Vec<u8>>);

impl AsRef<[u8]> for ArcBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

pub fn open(path: &str) -> io::Result<Source> {
    // Clones of the temporary file share one offset; every reader
    // seeks before it reads, so that is safe.
    match store().lock().unwrap().get(path) {
        Some(Held::Mem(d)) => return Ok(Source::Mem(Cursor::new(ArcBytes(d.clone())))),
        Some(Held::Disk(f)) => return f.try_clone().map(Source::File),
        None => {}
    }
    File::open(path).map(Source::File)
}

impl Read for Source {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Source::File(f) => f.read(buf),
            Source::Mem(c) => c.read(buf),
        }
    }
}

impl Seek for Source {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match self {
            Source::File(f) => f.seek(pos),
            Source::Mem(c) => c.seek(pos),
        }
    }
}
