//! unhfs: tar -x for Classic Macintosh HFS disk images.
//!
//! Every output (listing, JSON, extracted tree, messages) matches the C
//! reference in reference/ byte for byte; tests/run.sh checks both.

use unhfs::{compress, hfs, image, macenc, tree};

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::process::exit;

use tree::Tree;

const USAGE: &str = "Usage: unhfs [options] image\n\
\n\
Options:\n\
\x20 -t               List contents only\n\
\x20 -v               Verbose output\n\
\x20 -o               Overwrite existing files\n\
\x20 -k               Keep existing files\n\
\x20 -C DIR           Extract into DIR\n\
\x20 -c,--check       Read every fork of the image, write nothing\n\
\x20 --convert        Convert image only\n\
\x20 --debug          Enable debug output\n\
\x20 --encoding NAME  Read names that carry no script in their Finder\n\
\x20                  info as NAME, as a Mac with that system script\n\
\x20                  shows them (roman, centeuro, icelandic, turkish,\n\
\x20                  croatian, romanian, japanese, chinesetrad,\n\
\x20                  chinesesimp, korean, cyrillic, greek, arabic,\n\
\x20                  hebrew, farsi, thai). Default: guess per name.\n\
\x20 --json[=FILE]    Write JSON extraction manifest\n\
\x20                  (default: IMAGE.json)\n\
\x20 --json-file-tree[=FILE]  Write JSON filesystem tree manifest\n\
\x20                          (default: IMAGE-file-tree.json)\n\
\x20 --tjson[=FILE]  Alias for --json-file-tree\n\
\x20                 (default: IMAGE-file-tree.json)\n\
\x20 -O FILE          Output converted image\n\
\x20 --output FILE    Output converted image\n\
\x20 -z, --gzip       Image is gzip-compressed (found by itself too)\n\
\x20 -J, --xz         Image is xz-compressed (found by itself too)\n\
\x20 --zip, --7z      Image is in a zip or 7z archive\n\
\x20 --member NAME    Archive member to read (default: the only\n\
\x20                  file, else the first disk image)\n\
\x20 -I PROG          Decompress with PROG -d\n\
\x20 --use-compress-program=PROG  Same as -I PROG\n\
\x20 (compressed images: Rust unhfs only)\n";

#[derive(Default)]
struct Options {
    list: bool,
    verbose: bool,
    keep_existing: bool,
    check: bool,
    convert: bool,
    encoding: Option<&'static macenc::MacEncoding>,
    json: Option<Vec<u8>>,
    json_tree: Option<Vec<u8>>,
    json_flag: bool,
    json_tree_flag: bool,
    output_image: Option<Vec<u8>>,
    directory: Option<Vec<u8>>,
    image: Option<Vec<u8>>,
    files: Vec<Vec<u8>>,
    compress: Option<compress::Method>,
    member: Option<String>,
}

fn s(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn os(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}

/// IMAGE with its last '.' (anywhere in the string) replaced by EXT,
/// or EXT appended.
fn replace_ext(image: &[u8], ext: &[u8]) -> Vec<u8> {
    let mut v = match image.iter().rposition(|&c| c == b'.') {
        Some(k) => image[..k].to_vec(),
        None => image.to_vec(),
    };
    v.extend_from_slice(ext);
    v
}

fn parse(args: Vec<Vec<u8>>) -> Result<Options, ()> {
    let mut o = Options::default();
    let mut i = 1;
    while i < args.len() {
        let a = &args[i];
        if a.first() == Some(&b'-') {
            match a.as_slice() {
                b"-t" => o.list = true,
                b"-v" => o.verbose = true,
                b"-o" | b"--debug" | b"--nonenglish" => {}
                b"-k" => o.keep_existing = true,
                b"-c" | b"--check" => o.check = true,
                b"--convert" => o.convert = true,
                b"-z" | b"--gzip" => o.compress = Some(compress::Method::Gzip),
                b"-J" | b"--xz" => o.compress = Some(compress::Method::Xz),
                b"--zip" => o.compress = Some(compress::Method::Zip),
                b"--7z" => o.compress = Some(compress::Method::SevenZip),
                b"-I" | b"--use-compress-program" | b"--member" => {
                    i += 1;
                    if i >= args.len() {
                        eprintln!("{} requires an argument", s(a));
                        return Err(());
                    }
                    if a.as_slice() == b"--member" {
                        o.member = Some(s(&args[i]));
                    } else {
                        o.compress = Some(compress::Method::Program(s(&args[i])));
                    }
                }
                _ if a.starts_with(b"--use-compress-program=") => {
                    o.compress = Some(compress::Method::Program(s(&a[23..])));
                }
                _ if a.starts_with(b"--member=") => o.member = Some(s(&a[9..])),
                b"-C" => {
                    i += 1;
                    if i >= args.len() {
                        eprintln!("-C requires a directory");
                        return Err(());
                    }
                    o.directory = Some(args[i].clone());
                }
                b"--json" => {
                    o.json_flag = true;
                    o.json = None;
                }
                b"--json-file-tree" | b"--tjson" => {
                    o.json_tree_flag = true;
                    o.json_tree = None;
                }
                b"-O" | b"--output" => {
                    i += 1;
                    if i >= args.len() {
                        eprintln!("--output requires a filename");
                        return Err(());
                    }
                    o.output_image = Some(args[i].clone());
                }
                _ if a.starts_with(b"--encoding=") || a.as_slice() == b"--encoding" => {
                    let e = if a.len() > 10 && a[10] == b'=' {
                        Some(a[11..].to_vec())
                    } else if i + 1 < args.len() {
                        i += 1;
                        Some(args[i].clone())
                    } else {
                        None
                    };
                    let found = e.as_ref().and_then(|e| macenc::by_name(&s(e)));
                    match found {
                        Some(enc) => o.encoding = Some(enc),
                        None => {
                            let mut msg = format!("Unknown encoding: {}\nKnown:", s(e.as_deref().unwrap_or(b"")));
                            for x in macenc::ENCODINGS.iter() {
                                msg.push(' ');
                                msg.push_str(x.id);
                            }
                            eprintln!("{}", msg);
                            return Err(());
                        }
                    }
                }
                _ if a.starts_with(b"--json=") => {
                    o.json_flag = true;
                    if a.len() == 7 {
                        eprintln!("--json requires a filename");
                        return Err(());
                    }
                    o.json = Some(a[7..].to_vec());
                }
                _ if a.starts_with(b"--json-file-tree=") => {
                    o.json_tree_flag = true;
                    if a.len() == 17 {
                        eprintln!("--json-file-tree requires a filename");
                        return Err(());
                    }
                    o.json_tree = Some(a[17..].to_vec());
                }
                _ if a.starts_with(b"--tjson=") => {
                    o.json_tree_flag = true;
                    if a.len() == 8 {
                        eprintln!("--tjson requires a filename");
                        return Err(());
                    }
                    o.json_tree = Some(a[8..].to_vec());
                }
                _ => {
                    eprintln!("Unknown option: {}", s(a));
                    return Err(());
                }
            }
        } else if o.image.is_none() {
            o.image = Some(a.clone());
        } else {
            o.files.push(a.clone());
        }
        i += 1;
    }
    if o.check {
        return Ok(o);
    }
    let Some(image) = o.image.clone() else {
        eprint!("{}", USAGE);
        return Err(());
    };
    let image = compress::strip_suffix(&image).to_vec();
    if o.convert && o.output_image.is_none() {
        o.output_image = Some(replace_ext(&image, b".hfs"));
    }
    if o.json_flag && o.json.is_none() {
        o.json = Some(replace_ext(&image, b".json"));
    }
    if o.json_tree_flag && o.json_tree.is_none() {
        o.json_tree = Some(replace_ext(&image, b"-file-tree.json"));
    }
    Ok(o)
}

/// fnmatch(pattern, string, 0) in the C locale: byte-wise *, ?, [...]
/// and backslash escapes; '/' and leading '.' are not special.
fn fnmatch(p: &[u8], s: &[u8]) -> bool {
    if p.is_empty() {
        return s.is_empty();
    }
    match p[0] {
        b'*' => {
            let rest = &p[1..];
            (0..=s.len()).any(|k| fnmatch(rest, &s[k..]))
        }
        b'?' => !s.is_empty() && fnmatch(&p[1..], &s[1..]),
        b'[' => {
            if s.is_empty() {
                return false;
            }
            match bracket(&p[1..], s[0]) {
                Some((ok, used)) => ok && fnmatch(&p[1 + used..], &s[1..]),
                None => s[0] == b'[' && fnmatch(&p[1..], &s[1..]),
            }
        }
        b'\\' if p.len() > 1 => !s.is_empty() && s[0] == p[1] && fnmatch(&p[2..], &s[1..]),
        c => !s.is_empty() && s[0] == c && fnmatch(&p[1..], &s[1..]),
    }
}

/// Bracket expression after '['. Some((matched, bytes used incl ']')).
fn bracket(p: &[u8], c: u8) -> Option<(bool, usize)> {
    let mut i = 0;
    let neg = i < p.len() && (p[i] == b'!' || p[i] == b'^');
    if neg {
        i += 1;
    }
    let mut matched = false;
    let mut first = true;
    loop {
        if i >= p.len() {
            return None;
        }
        if p[i] == b']' && !first {
            return Some((matched != neg, i + 1));
        }
        first = false;
        if p[i] == b'[' && i + 1 < p.len() && p[i + 1] == b':' {
            if let Some(end) = p[i + 2..].windows(2).position(|w| w == b":]") {
                let name = &p[i + 2..i + 2 + end];
                let ok = match name {
                    b"alpha" => c.is_ascii_alphabetic(),
                    b"digit" => c.is_ascii_digit(),
                    b"alnum" => c.is_ascii_alphanumeric(),
                    b"upper" => c.is_ascii_uppercase(),
                    b"lower" => c.is_ascii_lowercase(),
                    b"space" => c == b' ' || (9..=13).contains(&c),
                    b"punct" => c.is_ascii_punctuation(),
                    b"xdigit" => c.is_ascii_hexdigit(),
                    b"cntrl" => c < 0x20 || c == 0x7F,
                    b"print" => (0x20..0x7F).contains(&c),
                    b"graph" => (0x21..0x7F).contains(&c),
                    b"blank" => c == b' ' || c == b'\t',
                    _ => return None,
                };
                matched |= ok;
                i += 2 + end + 2;
                continue;
            }
        }
        let mut lo = p[i];
        if lo == b'\\' && i + 1 < p.len() {
            i += 1;
            lo = p[i];
        }
        i += 1;
        if i + 1 < p.len() && p[i] == b'-' && p[i + 1] != b']' {
            let mut hi = p[i + 1];
            i += 2;
            if hi == b'\\' && i < p.len() {
                hi = p[i];
                i += 1;
            }
            if lo <= c && c <= hi {
                matched = true;
            }
        } else if lo == c {
            matched = true;
        }
    }
}

fn should_extract(o: &Options, path: &str) -> bool {
    if o.files.is_empty() {
        return true;
    }
    let pb = path.as_bytes();
    o.files.iter().any(|f| fnmatch(f, pb) || (f.is_empty() || pb.windows(f.len()).any(|w| w == f.as_slice())))
}

/// JSON string body: " \ \n \r \t escaped, other controls as \u00XX.
fn json_escape(out: &mut Vec<u8>, t: &[u8]) {
    for &c in t {
        match c {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            c if c < 0x20 || c == 0x7F => out.extend_from_slice(format!("\\u{:04x}", c).as_bytes()),
            c => out.push(c),
        }
    }
}

/// Listing text: controls as \r \t \n or \ooo, '\' as "\\".
fn listing_escape(out: &mut Vec<u8>, t: &str) {
    for &c in t.as_bytes() {
        match c {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b'\n' => out.extend_from_slice(b"\\n"),
            c if c < 0x20 || c == 0x7F => out.extend_from_slice(format!("\\{:03o}", c).as_bytes()),
            c => out.push(c),
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

/// "%Y-%m-%d %H:%M" of Unix seconds, UTC (days-from-civil inverse).
fn date(t: i64) -> String {
    let days = t.div_euclid(86400);
    let secs = t.rem_euclid(86400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", y, m, d, secs / 3600, secs % 3600 / 60)
}

fn open_tree(o: &Options) -> Result<(hfs::Volume, Tree), i32> {
    let image = o.image.as_ref().unwrap();
    let path = s(image);
    let Some(loc) = image::locate(&path) else {
        eprintln!("Unable to open image: {}", path);
        return Err(3);
    };
    let vol = hfs::Volume::open(&path, loc.off, loc.len).map_err(|_| -1)?;
    let tree = Tree::build(&vol, o.encoding).map_err(|_| -1)?;
    Ok((vol, tree))
}

fn locate_or_fail(o: &Options) -> Option<image::Located> {
    let path = s(o.image.as_ref().unwrap());
    let loc = image::locate(&path);
    if loc.is_none() {
        eprintln!("Unable to open image: {}", path);
    }
    loc
}

fn list(o: &Options) -> i32 {
    if locate_or_fail(o).is_none() {
        return 3;
    }
    let (_vol, t) = match open_tree(o) {
        Ok(x) => x,
        Err(_) => {
            eprintln!("Unable to read the HFS catalog: {}", s(o.image.as_ref().unwrap()));
            return 3;
        }
    };
    let mut out = Vec::new();
    for i in t.walk() {
        let path = t.unix_path(i);
        if !should_extract(o, &path) {
            continue;
        }
        let n = &t.nodes[i];
        let d = date(n.e.modify_time);
        if n.e.directory {
            out.extend_from_slice(format!("d {:9} {:>10} {:>10} {} ", "", "", "", d).as_bytes());
            listing_escape(&mut out, &path);
            out.extend_from_slice(b"/\n");
        } else {
            let tc = format!("{}/{}", macenc::ostype(&n.e.type_code), macenc::ostype(&n.e.creator));
            out.extend_from_slice(b"f ");
            listing_escape(&mut out, &tc);
            for _ in tc.len()..9 {
                out.push(b' ');
            }
            out.extend_from_slice(format!(" {:>10} {:>10} {} ", n.e.data_size, n.e.rsrc_size, d).as_bytes());
            listing_escape(&mut out, &path);
            out.push(b'\n');
        }
    }
    let _ = io::stdout().write_all(&out);
    0
}

fn check(o: &Options) -> i32 {
    if locate_or_fail(o).is_none() {
        return 3;
    }
    let (mut vol, t) = match open_tree(o) {
        Ok(x) => x,
        Err(_) => {
            eprintln!("Unable to read the HFS catalog: {}", s(o.image.as_ref().unwrap()));
            return 3;
        }
    };
    let (mut folders, mut files, mut bytes, mut errors) = (0u64, 0u64, 0u64, 0u64);
    let mut out = String::new();
    for i in t.walk() {
        let e = &t.nodes[i].e;
        if e.directory {
            folders += 1;
            continue;
        }
        files += 1;
        let d = vol.read_fork(e, 0).map(|v| v.len() as i64).unwrap_or(-1);
        let r = vol.read_fork(e, 1).map(|v| v.len() as i64).unwrap_or(-1);
        if d != e.data_size as i64 || r != e.rsrc_size as i64 {
            out.push_str(&format!(
                "error: short read {} (data {} of {}, rsrc {} of {})\n",
                t.unix_path(i),
                d,
                e.data_size,
                r,
                e.rsrc_size
            ));
            errors += 1;
        }
        if d > 0 {
            bytes += d as u64;
        }
        if r > 0 {
            bytes += r as u64;
        }
    }
    out.push_str(&format!("{} folders, {} files, {} bytes, {} errors\n", folders, files, bytes, errors));
    print!("{}", out);
    if errors > 0 {
        1
    } else {
        0
    }
}

fn indent(out: &mut Vec<u8>, depth: usize) {
    for _ in 0..depth {
        out.extend_from_slice(b"    ");
    }
}

fn tree_node(out: &mut Vec<u8>, t: &Tree, i: usize, depth: usize) {
    let n = &t.nodes[i];
    let (name, enc) = if n.parent.is_none() {
        match &n.e.uname {
            Some(u) => (unhfs::names::unix_component(u), "unicode"),
            None => t.dec.decode_name(&n.e.name, n.e.script),
        }
    } else {
        (n.unix_name.clone(), n.encoding)
    };
    let field = |out: &mut Vec<u8>, k: &str, v: &str| {
        indent(out, depth + 1);
        out.extend_from_slice(format!("\"{}\": \"", k).as_bytes());
        json_escape(out, v.as_bytes());
        out.extend_from_slice(b"\",\n");
    };
    let num = |out: &mut Vec<u8>, k: &str, v: String| {
        indent(out, depth + 1);
        out.extend_from_slice(format!("\"{}\": {},\n", k, v).as_bytes());
    };
    indent(out, depth);
    out.extend_from_slice(b"{\n");
    field(out, "name", &name);
    num(out, "name_hex", format!("\"{}\"", hex(&n.e.name)));
    field(out, "path", &t.unix_path(i));
    num(out, "cnid", n.e.cnid.to_string());
    num(out, "parent_cnid", n.e.parent.to_string());
    num(out, "directory", n.e.directory.to_string());
    num(out, "data_size", n.e.data_size.to_string());
    num(out, "resource_size", n.e.rsrc_size.to_string());
    num(out, "create_time", n.e.create_time.to_string());
    num(out, "modify_time", n.e.modify_time.to_string());
    let script = if n.e.script & 0x80 != 0 { (n.e.script & 0x7F) as i32 } else { -1 };
    num(out, "script", script.to_string());
    num(out, "encoding", format!("\"{}\"", enc));
    field(out, "type", &macenc::ostype(&n.e.type_code));
    field(out, "creator", &macenc::ostype(&n.e.creator));
    indent(out, depth + 1);
    out.extend_from_slice(b"\"children\": [");
    if !n.children.is_empty() {
        out.push(b'\n');
    }
    for (k, &c) in n.children.iter().enumerate() {
        tree_node(out, t, c, depth + 2);
        if k + 1 != n.children.len() {
            out.push(b',');
        }
        out.push(b'\n');
    }
    if !n.children.is_empty() {
        indent(out, depth + 1);
    }
    out.extend_from_slice(b"]\n");
    indent(out, depth);
    out.push(b'}');
}

struct Manifest {
    buf: Vec<u8>,
    first: bool,
}

#[allow(clippy::too_many_arguments)]
fn manifest_record(
    m: &mut Manifest,
    t: &Tree,
    i: usize,
    dest: &[u8],
    ok: bool,
    actual: (u64, u64),
    files: (&[u8], &[u8]),
    exists: (bool, bool),
) {
    let n = &t.nodes[i];
    let b = &mut m.buf;
    if !m.first {
        b.extend_from_slice(b",\n");
    }
    m.first = false;
    let kv = |b: &mut Vec<u8>, k: &str, v: &[u8]| {
        b.extend_from_slice(format!("      \"{}\":\"", k).as_bytes());
        json_escape(b, v);
        b.extend_from_slice(b"\",\n");
    };
    b.extend_from_slice(b"    {\n");
    kv(b, "hfs_path", t.mac_path(i).as_bytes());
    kv(b, "unix_path", t.unix_path(i).as_bytes());
    kv(b, "output", dest);
    kv(b, "data_file", files.0);
    kv(b, "resource_file", files.1);
    kv(b, "filename", n.mac_name.as_bytes());
    b.extend_from_slice(format!("      \"name_hex\":\"{}\",\n", hex(&n.e.name)).as_bytes());
    let (ty, cr) = if n.e.directory {
        ("DIR".to_string(), "????".to_string())
    } else {
        (macenc::ostype(&n.e.type_code), macenc::ostype(&n.e.creator))
    };
    kv(b, "type", ty.as_bytes());
    kv(b, "creator", cr.as_bytes());
    b.extend_from_slice(
        format!(
            "      \"expected\":{{\n        \"data\":{},\n        \"resource\":{}\n      }},\n",
            n.e.data_size, n.e.rsrc_size
        )
        .as_bytes(),
    );
    b.extend_from_slice(
        format!("      \"actual\":{{\n        \"data\":{},\n        \"resource\":{}\n      }},\n", actual.0, actual.1)
            .as_bytes(),
    );
    b.extend_from_slice(
        format!("      \"exists\":{{\n        \"data\":{},\n        \"resource\":{}\n      }},\n", exists.0, exists.1)
            .as_bytes(),
    );
    b.extend_from_slice(format!("      \"directory\":{},\n", n.e.directory).as_bytes());
    b.extend_from_slice(format!("      \"success\":{}\n", ok).as_bytes());
    b.extend_from_slice(b"    }");
}

/// "%" before the last path component.
fn percent_name(dest: &[u8]) -> Vec<u8> {
    match dest.iter().rposition(|&c| c == b'/') {
        Some(k) => {
            let mut v = dest[..=k].to_vec();
            v.push(b'%');
            v.extend_from_slice(&dest[k + 1..]);
            v
        }
        None => {
            let mut v = vec![b'%'];
            v.extend_from_slice(dest);
            v
        }
    }
}

fn mkdir_p(p: &[u8]) -> bool {
    !p.is_empty() && fs::create_dir_all(os(p)).is_ok()
}

fn make_parent_dirs(p: &[u8]) -> bool {
    match p.iter().rposition(|&c| c == b'/') {
        Some(0) | None => true,
        Some(k) => mkdir_p(&p[..k]),
    }
}

fn file_size(p: &[u8]) -> Option<u64> {
    fs::metadata(os(p)).ok().map(|m| m.len())
}

fn extract(o: &Options) -> i32 {
    let image = o.image.clone().unwrap();
    let Some(loc) = locate_or_fail(o) else { return 3 };
    let path = s(&image);
    let mut manifest = Manifest { buf: Vec::new(), first: true };
    if o.json.is_some() {
        manifest.buf.extend_from_slice(b"{\n  \"image\":\"");
        json_escape(&mut manifest.buf, &image);
        manifest.buf.extend_from_slice(b"\",\n  \"files\":[\n");
        // Created now, as the C version does.
        if fs::File::create(os(o.json.as_ref().unwrap())).is_err() {
            eprintln!("Unable to create JSON manifest.");
            return 1;
        }
    }
    let opened = hfs::Volume::open(&path, loc.off, loc.len)
        .and_then(|v| Tree::build(&v, o.encoding).map(|t| (v, t)));
    if let Some(tp) = &o.json_tree {
        let Ok((_, t)) = &opened else {
            eprintln!("Unable to open HFS tree for JSON file-tree manifest.");
            // The C version exits here with the manifest opened: only
            // its header is in the file.
            if let Some(jp) = &o.json {
                let _ = fs::write(os(jp), &manifest.buf);
            }
            return 1;
        };
        let mut out = Vec::new();
        tree_node(&mut out, t, 0, 0);
        out.push(b'\n');
        if fs::write(os(tp), &out).is_err() {
            eprintln!("Unable to create JSON file-tree manifest.");
            return 1;
        }
    }
    let root: Vec<u8> = match &o.directory {
        Some(d) => d.clone(),
        None => {
            let image = compress::strip_suffix(&image);
            let base = match image.iter().rposition(|&c| c == b'/') {
                Some(k) => &image[k + 1..],
                None => &image[..],
            };
            let name = match base.iter().rposition(|&c| c == b'.') {
                Some(k) => &base[..k],
                None => base,
            };
            let mut v = b"./".to_vec();
            v.extend_from_slice(name);
            v
        }
    };
    if !mkdir_p(&root) {
        eprintln!("Failed to create extraction directory.");
        return 1;
    }
    let mut stdout = io::stdout();
    let _ = stdout.write_all(format!("Extracting into {}\n", s(&root)).as_bytes());
    let mut failures = false;
    let walk_ok = opened.is_ok();
    if let Ok((mut vol, t)) = opened {
        for i in t.walk() {
            let up = t.unix_path(i);
            if !should_extract(o, &up) {
                continue;
            }
            let mut dest = root.clone();
            dest.push(b'/');
            dest.extend_from_slice(up.as_bytes());
            let e = t.nodes[i].e.clone();
            if e.directory {
                if !mkdir_p(&dest) {
                    eprintln!("Failed to create directory: {}", s(&dest));
                    failures = true;
                    if o.json.is_some() {
                        manifest_record(&mut manifest, &t, i, &dest, false, (0, 0), (b"", b""), (false, false));
                    }
                    continue;
                }
                if o.verbose {
                    let _ = stdout.write_all(format!("Created directory: {}\n", s(&dest)).as_bytes());
                }
                if o.json.is_some() {
                    manifest_record(&mut manifest, &t, i, &dest, true, (0, 0), (b"", b""), (false, false));
                }
                continue;
            }
            let ok = copy_file(o, &mut vol, &e, &dest, &up, &mut stdout);
            if !ok {
                eprintln!("Failed to extract: {}", up);
                let _ = fs::remove_file(os(&dest));
                let mut fp = dest.clone();
                fp.extend_from_slice(b".failed");
                if make_parent_dirs(&fp) {
                    let _ = fs::write(os(&fp), b"Extraction failed\n");
                }
                failures = true;
                if o.json.is_some() {
                    manifest_record(&mut manifest, &t, i, &dest, false, (0, 0), (b"", b""), (false, false));
                }
                continue;
            }
            let rf = percent_name(&dest);
            let ds = file_size(&dest);
            let rs = file_size(&rf);
            if o.verbose {
                let _ = stdout.write_all(format!("Extracted {}\n", s(&dest)).as_bytes());
            }
            if o.json.is_some() {
                manifest_record(
                    &mut manifest,
                    &t,
                    i,
                    &dest,
                    true,
                    (ds.unwrap_or(0), rs.unwrap_or(0)),
                    (&dest, &rf),
                    (ds.is_some(), rs.is_some()),
                );
            }
        }
    }
    let _ = stdout.write_all(b"Done.\n");
    if let Some(jp) = &o.json {
        manifest.buf.extend_from_slice(b"\n  ]\n}\n");
        let _ = fs::write(os(jp), &manifest.buf);
    }
    if !walk_ok || failures {
        1
    } else {
        0
    }
}

fn copy_file(o: &Options, vol: &mut hfs::Volume, e: &hfs::Entry, dest: &[u8], _up: &str, stdout: &mut io::Stdout) -> bool {
    if !make_parent_dirs(dest) {
        return false;
    }
    if o.keep_existing && Path::new(&os(dest)).exists() {
        if o.verbose {
            let _ = stdout.write_all(format!("Kept existing {}\n", s(dest)).as_bytes());
        }
        return true;
    }
    let data = match vol.read_fork(e, 0) {
        Ok(d) => d,
        Err(_) => return false,
    };
    if let Err(err) = fs::write(os(dest), &data) {
        eprintln!("Cannot create {}: {}", s(dest), err);
        return false;
    }
    if e.rsrc_size > 0 {
        let r = match vol.read_fork(e, 1) {
            Ok(r) => r,
            Err(_) => return false,
        };
        let rf = percent_name(dest);
        if let Err(err) = fs::write(os(&rf), &r) {
            eprintln!("Cannot create {}: {}", s(&rf), err);
            return false;
        }
    }
    true
}

fn main() {
    let args: Vec<Vec<u8>> = std::env::args_os().map(|a| a.as_bytes().to_vec()).collect();
    let Ok(o) = parse(args) else { exit(1) };
    if let Some(img) = &o.image {
        // Compressed: decompress first, as tar does; the reader then
        // finds the bytes under the image's path.
        let path = s(img);
        let method = o.compress.clone().or_else(|| compress::detect(&path));
        if let Some(m) = method {
            match compress::decompress(&path, &m, o.member.as_deref()) {
                Ok(data) => compress::register(&path, data),
                Err(e) => {
                    eprintln!("{}: {}", path, e);
                    exit(1);
                }
            }
        }
    }
    let code = if o.check {
        if o.image.is_none() {
            println!("unhfs reads HFS with its built-in libhfs; no external tools are needed.");
            0
        } else {
            check(&o)
        }
    } else if o.convert {
        let image = o.image.clone().unwrap();
        let mut out = o.output_image.clone().unwrap();
        if out.is_empty() {
            out = replace_ext(&image, b".hfs");
        }
        if out == image {
            eprintln!("Output would overwrite the input: {}", s(&out));
            1
        } else if image::convert(&s(&image), &s(&out)) {
            println!("Wrote {}", s(&out));
            0
        } else {
            eprintln!("Conversion failed: {}", s(&image));
            1
        }
    } else if o.list {
        list(&o)
    } else {
        extract(&o)
    };
    let _ = io::stdout().flush();
    exit(code);
}
