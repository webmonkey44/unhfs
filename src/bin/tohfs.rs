//! tohfs: make a Classic Mac HFS disk image from a folder, like zip to
//! unhfs's unzip. Reads the layout unhfs extracts: NAME for the data
//! fork, %NAME for the resource fork. With --tjson, names, scripts,
//! types, creators and dates come from an unhfs tree file, so
//! unhfs -> tohfs gives back the same catalog.

use std::collections::HashMap;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::process::exit;
use unhfs::compress::{self, Method};
use unhfs::hfsw::{self, FileSink, Fork, Item, Options};
use unhfs::image::{self, Format};
use unhfs::json::{self, Value};
use unhfs::macenc::{self, MacEncoding};

const USAGE: &str = "\
Usage: tohfs [options] DIR [OUTPUT]   (OUTPUT - = standard output)
Make an HFS disk image from DIR (NAME = data fork, %NAME = resource fork).
Without OUTPUT the image is DIR's name + .hfs (or the -f format's suffix).
With -z, -J, --zip or --7z, a missing .gz, .xz, .zip or .7z is added to
the name, as gzip, xz, zip and 7z do.

Options:
  -f, --format FMT  raw, dc42, hda or cdr (default: from OUTPUT's extension:
                    .hfs .dsk = raw, .image .img = dc42, .hda .hdv = hda,
                    .cdr .iso .toast = cdr)
  -n, --name NAME   Volume name (default: tree file's, else DIR's name)
  -s, --size SIZE   Volume size, e.g. 800K, 1440K, 20M (default: smallest fit)
      --free SIZE   Extra free space when --size is not given
  -e, --encoding E  Encode names in E (MacRoman variants unflagged, other
                    scripts with the script flag); default: MacRoman, else
                    the first script that holds the name
  -t, --tjson FILE  unhfs --tjson tree file: exact names, scripts, types,
                    creators and dates
      --locked      Mark the volume locked (as on CDs)
  -z, --gzip        Compress with gzip, as tar -z
  -J, --xz          Compress with xz, as tar -J
      --zip         Put the image in a zip archive (needs zip)
      --7z          Put the image in a 7z archive (needs 7-Zip: 7zz, 7z,
                    7za or 7zr)
  -a, --auto-compress  Choose from OUTPUT's suffix: .gz .xz .zip .7z
  -I, --use-compress-program PROG  Compress with PROG, as tar -I
  -0 ... -9         Compression level, passed on in the program's own
                    form (gzip/xz/zip -N, 7z -mxN); default: its own
  -b, --boot IMAGE  Copy the boot blocks from IMAGE (any format unhfs reads),
                    so 68k and Old World Macs can start from the disk
      --no-bless    Do not bless the System Folder (by default the folder
                    holding the System and Finder files is blessed)
  -v, --verbose     List what is written
  -h, --help        Show this help

Dates are file mtimes unless SOURCE_DATE_EPOCH is set. Output depends only
on the input: the same folder gives the same bytes. Images bigger than half
the free memory (or UNHFS_MEMORY) are built on disk: in OUTPUT itself, or in
a temporary file when compressing.
";

fn die(msg: &str) -> ! {
    eprintln!("tohfs: {}", msg);
    exit(1);
}

fn size_arg(s: &str) -> u64 {
    let (num, mul) = match s.as_bytes().last() {
        Some(b'K' | b'k') => (&s[..s.len() - 1], 1024),
        Some(b'M' | b'm') => (&s[..s.len() - 1], 1024 * 1024),
        Some(b'G' | b'g') => (&s[..s.len() - 1], 1024 * 1024 * 1024),
        _ => (s, 1),
    };
    match num.parse::<u64>() {
        Ok(n) => n * mul,
        Err(_) => die(&format!("bad size '{}'", s)),
    }
}

/// Unicode -> Mac bytes for one encoding (inverse of its table).
struct Encoder {
    enc: &'static MacEncoding,
    single: HashMap<u32, u16>,
    seqs: Vec<(&'static [u32], u16)>,
}

impl Encoder {
    fn new(enc: &'static MacEncoding) -> Encoder {
        let mut single = HashMap::new();
        // Lowest code wins when several map to one character.
        for &(code, cp) in enc.map.iter().rev() {
            single.insert(cp as u32, code);
        }
        let mut seqs: Vec<(&'static [u32], u16)> = enc
            .seq
            .iter()
            .filter(|(_, s)| !s.iter().any(|c| (0xF860..=0xF87F).contains(c)))
            .map(|&(code, s)| (s, code))
            .collect();
        seqs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.1.cmp(&b.1)));
        Encoder { enc, single, seqs }
    }

    fn encode(&self, s: &str) -> Option<Vec<u8>> {
        let cps: Vec<u32> = s.chars().map(|c| c as u32).collect();
        let mut out = Vec::new();
        let mut i = 0;
        'outer: while i < cps.len() {
            for (seq, code) in &self.seqs {
                if cps[i..].starts_with(seq) {
                    push_code(&mut out, *code);
                    i += seq.len();
                    continue 'outer;
                }
            }
            let c = cps[i];
            match self.single.get(&c) {
                Some(&code) => push_code(&mut out, code),
                None if c < 0x80 => out.push(c as u8),
                None => return None,
            }
            i += 1;
        }
        // Must decode back to the same text.
        if self.enc.decode(&out).as_deref() != Some(s) {
            return None;
        }
        Some(out)
    }
}

fn push_code(out: &mut Vec<u8>, code: u16) {
    if code > 0xFF {
        out.push((code >> 8) as u8);
    }
    out.push(code as u8);
}

struct Names {
    forced: Option<Encoder>,
    all: Vec<Encoder>,
}

impl Names {
    /// Mac bytes and Finder script byte for a Unix name.
    fn encode(&self, unix: &str) -> (Vec<u8>, u8) {
        let name = unix.replace('\u{2215}', "/");
        let flag = |e: &MacEncoding| if e.script > 0 { 0x80 | e.script as u8 } else { 0 };
        if let Some(f) = &self.forced {
            if let Some(b) = f.encode(&name) {
                return (b, flag(f.enc));
            }
        }
        for e in &self.all {
            if let Some(b) = e.encode(&name) {
                return (b, flag(e.enc));
            }
        }
        // No Mac script holds it (emoji and the like): MacRoman with
        // '_' for each such character.
        let safe: String = name
            .chars()
            .map(|c| if self.all[0].encode(&c.to_string()).is_some() { c } else { '_' })
            .collect();
        eprintln!("tohfs: {}: no Mac OS script holds this name, stored as {}", unix, safe);
        (self.all[0].encode(&safe).unwrap_or_default(), 0)
    }
}

/// Cuts NAME to MAX bytes on a character boundary of ENC, keeping a
/// short extension.
fn fit(name: &[u8], max: usize, enc_lead: Option<&MacEncoding>) -> Vec<u8> {
    if name.len() <= max {
        return name.to_vec();
    }
    let ext = match name.iter().rposition(|&c| c == b'.') {
        Some(k) if name.len() - k <= 6 && k > 0 => name[k..].to_vec(),
        _ => Vec::new(),
    };
    let keep = max - ext.len();
    // Walk characters so a 2-byte code is never split.
    let mut i = 0;
    let utf8 = std::str::from_utf8(name).is_ok() && enc_lead.is_none();
    while i < keep {
        let w = if utf8 {
            match name[i] {
                0xF0..=0xFF => 4,
                0xE0..=0xEF => 3,
                0xC0..=0xDF => 2,
                _ => 1,
            }
        } else if enc_lead.is_some_and(|e| e.is_lead(name[i])) {
            2
        } else {
            1
        };
        if i + w > keep {
            break;
        }
        i += w;
    }
    let mut v = name[..i].to_vec();
    v.extend_from_slice(&ext);
    v
}

fn script_enc(script: u8) -> Option<&'static MacEncoding> {
    if script & 0x80 != 0 {
        macenc::by_script((script & 0x7F) as i32).filter(|e| e.lead.iter().any(|&w| w != 0))
    } else {
        None
    }
}

/// Mac bytes of an OSType shown as MacRoman text by unhfs.
fn ostype(s: &str, roman: &Encoder) -> [u8; 4] {
    let mut t = [0u8; 4];
    if let Some(b) = roman.encode(s) {
        for (k, c) in b.iter().take(4).enumerate() {
            t[k] = *c;
        }
    }
    t
}

fn hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// Type and creator for files without a tree file.
fn guess_type(name: &str) -> ([u8; 4], [u8; 4]) {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let (t, c): (&[u8; 4], &[u8; 4]) = match ext.as_str() {
        "txt" | "text" | "md" | "c" | "h" | "r" | "p" | "pas" | "s" | "a" | "rs" | "html" | "htm" | "csv" => (b"TEXT", b"ttxt"),
        "pict" | "pct" => (b"PICT", b"ttxt"),
        "gif" => (b"GIFf", b"ogle"),
        "jpg" | "jpeg" => (b"JPEG", b"ogle"),
        "png" => (b"PNGf", b"ogle"),
        "sit" => (b"SIT!", b"SIT!"),
        "hqx" => (b"TEXT", b"SITx"),
        "bin" => (b"BINA", b"SITx"),
        "pdf" => (b"PDF ", b"CARO"),
        "mov" => (b"MooV", b"TVOD"),
        "aif" | "aiff" => (b"AIFF", b"TVOD"),
        _ => return ([0; 4], [0; 4]),
    };
    (*t, *c)
}

struct Ctx<'a> {
    names: Names,
    roman: Encoder,
    tree: HashMap<String, &'a Value>,
    epoch: Option<i64>,
    verbose: bool,
    items: Vec<Item>,
}

impl Ctx<'_> {
    fn times(&self, meta: Option<&Value>, md: &fs::Metadata) -> (i64, i64) {
        if let Some(m) = meta {
            if let (Some(c), Some(t)) = (m.int("create_time"), m.int("modify_time")) {
                return (c, t);
            }
        }
        let t = self.epoch.unwrap_or_else(|| md.mtime());
        (t, t)
    }

    /// Adds DIR (Unix path REL under ROOT) as item IDX's children.
    fn walk(&mut self, root: &str, rel: &str, idx: usize) {
        let full = if rel.is_empty() { root.to_string() } else { format!("{}/{}", root, rel) };
        let mut ents: Vec<(Vec<u8>, bool)> = match fs::read_dir(&full) {
            Ok(rd) => rd
                .filter_map(|e| e.ok())
                .map(|e| {
                    let dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    (e.file_name().as_bytes().to_vec(), dir)
                })
                .collect(),
            Err(e) => die(&format!("{}: {}", full, e)),
        };
        ents.sort();
        let names: std::collections::HashSet<Vec<u8>> = ents.iter().map(|e| e.0.clone()).collect();
        let mut kids: Vec<usize> = Vec::new();
        for (raw, dir) in &ents {
            // %NAME next to NAME is NAME's resource fork.
            if !dir && raw.first() == Some(&b'%') && names.contains(&raw[1..]) && raw.len() > 1 {
                continue;
            }
            let Ok(uname) = std::str::from_utf8(raw) else {
                eprintln!("tohfs: skipping non-UTF-8 name in {}", full);
                continue;
            };
            let urel = if rel.is_empty() { uname.to_string() } else { format!("{}/{}", rel, uname) };
            let path = format!("{}/{}", root, urel);
            let md = match fs::metadata(&path) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("tohfs: {}: {}", path, e);
                    continue;
                }
            };
            let meta = self.tree.get(&urel).copied();
            let (name, script) = match meta.and_then(|m| m.str("name_hex")).and_then(hex) {
                Some(b) if !b.is_empty() => {
                    let s = meta.and_then(|m| m.int("script")).unwrap_or(-1);
                    (b, if s >= 0 { 0x80 | (s as u8 & 0x7F) } else { 0 })
                }
                _ => self.names.encode(uname),
            };
            let name = fit(&name, 31, script_enc(script));
            let (ct, mt) = self.times(meta, &md);
            let mut it = Item::new_dir(name);
            it.script = script;
            it.create_time = ct;
            it.modify_time = mt;
            if *dir {
                let k = self.items.len();
                self.items.push(it);
                kids.push(k);
                if self.verbose {
                    eprintln!("{}/", urel);
                }
                self.walk(root, &urel, k);
            } else {
                it.dir = false;
                // Read when the volume is written, not now: a big folder
                // need not fit in memory.
                it.data = Fork::File(path.clone().into(), md.len());
                let rpath = match urel.rsplit_once('/') {
                    Some((d, f)) => format!("{}/{}/%{}", root, d, f),
                    None => format!("{}/%{}", root, urel),
                };
                if names.contains(&[b"%".as_slice(), raw].concat()) {
                    let n = fs::metadata(&rpath).unwrap_or_else(|e| die(&format!("{}: {}", rpath, e))).len();
                    it.rsrc = Fork::File(rpath.clone().into(), n);
                }
                match meta {
                    Some(m) => {
                        it.type_code = ostype(m.str("type").unwrap_or(""), &self.roman);
                        it.creator = ostype(m.str("creator").unwrap_or(""), &self.roman);
                    }
                    None => (it.type_code, it.creator) = guess_type(uname),
                }
                if it.data.len() > i32::MAX as u64 || it.rsrc.len() > i32::MAX as u64 {
                    die(&format!("{}: over 2 GB, too large for Mac OS", path));
                }
                if self.verbose {
                    eprintln!("{} ({} + {} bytes)", urel, it.data.len(), it.rsrc.len());
                }
                kids.push(self.items.len());
                self.items.push(it);
            }
        }
        // Names Mac OS sees as equal get "~2", "~3"... (rare: case only,
        // or names cut to 31 bytes).
        let mut taken: Vec<Vec<u8>> = Vec::new();
        for &k in &kids {
            let base = self.items[k].name.clone();
            let enc = script_enc(self.items[k].script);
            let mut name = base.clone();
            let mut n = 2;
            while taken.iter().any(|t| hfsw::same_name(t, &name)) {
                let suf = format!("~{}", n).into_bytes();
                name = fit(&base, 31 - suf.len(), enc);
                name.extend_from_slice(&suf);
                n += 1;
            }
            if name != base {
                eprintln!("tohfs: renamed a clashing name to {}", String::from_utf8_lossy(&name));
                self.items[k].name = name.clone();
            }
            taken.push(name);
        }
        self.items[idx].children = kids;
    }
}

/// The folder whose files include System ('zsys') and Finder ('FNDR'),
/// or files named so; nearest the root first.
fn find_system_folder(items: &[Item]) -> Option<usize> {
    let has = |d: &Item, t: &[u8; 4], n: &[u8]| {
        d.children.iter().any(|&c| !items[c].dir && (&items[c].type_code == t || hfsw::same_name(&items[c].name, n)))
    };
    let mut level = vec![0usize];
    while !level.is_empty() {
        for &d in &level {
            if has(&items[d], b"zsys", b"System") && has(&items[d], b"FNDR", b"Finder") {
                return Some(d);
            }
        }
        level = level.iter().flat_map(|&d| items[d].children.iter().copied().filter(|&c| items[c].dir)).collect();
    }
    None
}

/// The 1024 boot-block bytes of an HFS image.
fn read_boot(path: &str) -> Vec<u8> {
    use std::io::{Read, Seek, SeekFrom};
    let loc = image::locate(path).unwrap_or_else(|| die(&format!("{}: no HFS volume found", path)));
    let mut f = fs::File::open(path).unwrap_or_else(|e| die(&format!("{}: {}", path, e)));
    let mut b = vec![0u8; 1024];
    if f.seek(SeekFrom::Start(loc.off)).is_err() || f.read_exact(&mut b).is_err() {
        die(&format!("{}: cannot read boot blocks", path));
    }
    if &b[..2] != b"LK" {
        die(&format!("{}: has no boot blocks", path));
    }
    b
}

fn index_tree<'a>(v: &'a Value, map: &mut HashMap<String, &'a Value>) {
    if let Some(p) = v.str("path") {
        map.insert(p.to_string(), v);
    }
    for c in v.arr("children") {
        index_tree(c, map);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut format: Option<Format> = None;
    let (mut vname, mut tjson, mut encoding): (Option<String>, Option<String>, Option<String>) = (None, None, None);
    let (mut size, mut free, mut locked, mut verbose) = (0u64, 0u64, false, false);
    let (mut boot, mut bless) = (None::<String>, true);
    let (mut method, mut auto, mut level): (Option<Method>, bool, Option<u8>) = (None, false, None);
    let mut pos: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let (key, inline) = match a.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k, Some(v.to_string())),
            _ => (a, None),
        };
        let mut val = || -> String {
            if let Some(v) = &inline {
                return v.clone();
            }
            i += 1;
            args.get(i).cloned().unwrap_or_else(|| die(&format!("{} needs a value", key)))
        };
        match key {
            "-h" | "--help" => {
                print!("{}", USAGE);
                return;
            }
            "-f" | "--format" => {
                let v = val();
                format = Some(Format::by_name(&v).unwrap_or_else(|| die(&format!("unknown format '{}'", v))));
            }
            "-n" | "--name" => vname = Some(val()),
            "-s" | "--size" => size = size_arg(&val()),
            "--free" => free = size_arg(&val()),
            "-e" | "--encoding" => encoding = Some(val()),
            "-t" | "--tjson" | "--json-file-tree" => tjson = Some(val()),
            "--locked" => locked = true,
            "-z" | "--gzip" => method = Some(Method::Gzip),
            "-J" | "--xz" => method = Some(Method::Xz),
            "--zip" => method = Some(Method::Zip),
            "--7z" => method = Some(Method::SevenZip),
            "-a" | "--auto-compress" => auto = true,
            "-I" | "--use-compress-program" => method = Some(Method::Program(val())),
            _ if a.len() == 2 && a.starts_with('-') && a.as_bytes()[1].is_ascii_digit() => {
                level = Some(a.as_bytes()[1] - b'0')
            }
            "-b" | "--boot" => boot = Some(val()),
            "--no-bless" => bless = false,
            "-v" | "--verbose" => verbose = true,
            _ if a.starts_with('-') && a.len() > 1 => die(&format!("unknown option '{}'\n{}", a, USAGE)),
            _ => pos.push(a.to_string()),
        }
        i += 1;
    }
    if pos.is_empty() || pos.len() > 2 {
        eprint!("{}", USAGE);
        exit(2);
    }
    let dir = pos[0].trim_end_matches('/').to_string();
    let dir = if dir.is_empty() { "/".to_string() } else { dir };
    let mut out = match pos.get(1) {
        Some(o) => o.clone(),
        None => {
            let base = fs::canonicalize(&dir)
                .ok()
                .and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned()))
                .unwrap_or_else(|| "Untitled".to_string());
            format!("{}.{}", base, ext_of(format.unwrap_or(Format::Raw)))
        }
    };
    if auto && method.is_none() {
        method = compress::by_suffix(&out);
    }
    // gzip and xz always add their suffix, zip and 7z when the name has
    // none: so does tohfs. "-I PROG" has no known suffix.
    let want = match method {
        Some(Method::Gzip) => Some(".gz"),
        Some(Method::Xz) => Some(".xz"),
        Some(Method::Zip) => Some(".zip"),
        Some(Method::SevenZip) => Some(".7z"),
        _ => None,
    };
    if let Some(suf) = want {
        if out != "-" && !out.to_ascii_lowercase().ends_with(suf) {
            out.push_str(suf);
        }
    }
    let format = format.unwrap_or_else(|| Format::by_path(&out));
    if !fs::metadata(&dir).map(|m| m.is_dir()).unwrap_or(false) {
        die(&format!("{}: not a folder", dir));
    }

    let tree_text = tjson.as_ref().map(|f| fs::read_to_string(f).unwrap_or_else(|e| die(&format!("{}: {}", f, e))));
    let tree = tree_text.as_ref().map(|t| json::parse(t).unwrap_or_else(|e| die(&format!("tree file: {}", e))));
    let mut map = HashMap::new();
    if let Some(t) = &tree {
        index_tree(t, &mut map);
    }

    // MacRoman first, then the scripts, then the Roman variants.
    let order = [
        "roman", "japanese", "chinesetrad", "chinesesimp", "korean", "arabic", "hebrew", "greek", "cyrillic",
        "thai", "centeuro", "turkish", "icelandic", "croatian", "romanian", "farsi",
    ];
    let forced = encoding.map(|e| Encoder::new(macenc::by_name(&e).unwrap_or_else(|| die(&format!("unknown encoding '{}'", e)))));
    let all = order.iter().filter_map(|id| macenc::by_name(id)).map(Encoder::new).collect();
    let epoch = std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|s| s.trim().parse::<i64>().ok());
    let mut ctx = Ctx {
        names: Names { forced, all },
        roman: Encoder::new(macenc::roman()),
        tree: map,
        epoch,
        verbose,
        items: Vec::new(),
    };

    // Root folder = volume.
    let root_meta = ctx.tree.get("").copied();
    let (vbytes, vscript) = match (&vname, root_meta.and_then(|m| m.str("name_hex")).and_then(hex)) {
        (Some(n), _) => ctx.names.encode(n),
        (None, Some(b)) if !b.is_empty() => (b, 0),
        _ => {
            let base = fs::canonicalize(&dir)
                .ok()
                .and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned()))
                .unwrap_or_else(|| "Untitled".to_string());
            ctx.names.encode(&base)
        }
    };
    let md = fs::metadata(&dir).unwrap_or_else(|e| die(&format!("{}: {}", dir, e)));
    let (ct, mt) = ctx.times(root_meta, &md);
    let mut root = Item::new_dir(fit(&vbytes, 27, script_enc(vscript)));
    root.script = vscript;
    root.create_time = ct;
    root.modify_time = mt;
    ctx.items.push(root);
    ctx.walk(&dir, "", 0);

    let bless = if bless { find_system_folder(&ctx.items) } else { None };
    if let (Some(b), true) = (bless, verbose) {
        eprintln!("blessed: {}", String::from_utf8_lossy(&ctx.items[b].name));
    }
    let boot = boot.map(|f| read_boot(&f));
    let opt = Options { size, free, locked, bless, boot };
    let vname = ctx.items[0].name.clone();
    // Name inside a zip or 7z: OUTPUT's name without the archive suffix.
    let member = {
        let b = out.rsplit('/').next().unwrap_or(&out).to_string();
        let st = String::from_utf8_lossy(compress::strip_suffix(b.as_bytes())).into_owned();
        if out == "-" || st.is_empty() { format!("image.{}", ext_of(format)) } else { st }
    };
    let mtime = ctx.items[0].modify_time;

    // In memory if it fits, else on disk.
    let data_bytes: u64 = ctx.items.iter().map(|i| i.data.len() + i.rsrc.len()).sum();
    let on_disk = data_bytes + size > compress::memory_limit();
    let vol_len;
    if !on_disk {
        let vol = hfsw::build(&ctx.items, &opt).unwrap_or_else(|e| die(&e.to_string()));
        vol_len = vol.len() as u64;
        let img = image::wrap(&vol, &vname, format);
        drop(vol);
        emit(&mut std::io::Cursor::new(img), method.as_ref(), level, &out, &member, mtime);
    } else {
        let direct = method.is_none() && out != "-";
        let file = if direct {
            fs::File::options().read(true).write(true).create(true).truncate(true).open(&out)
        } else {
            compress::disk_temp()
        }
        .unwrap_or_else(|e| die(&format!("{}: {}", out, e)));
        let mut sink = FileSink { file, base: image::prefix_len(format) };
        vol_len = hfsw::build_into(&ctx.items, &opt, &mut sink).unwrap_or_else(|e| die(&e.to_string()));
        image::finish_file(&mut sink.file, vol_len, &vname, format).unwrap_or_else(|e| die(&format!("{}: {}", out, e)));
        if !direct {
            use std::io::{Seek, SeekFrom};
            sink.file.seek(SeekFrom::Start(0)).unwrap_or_else(|e| die(&e.to_string()));
            emit(&mut sink.file, method.as_ref(), level, &out, &member, mtime);
        }
    }
    if out == "-" {
        return;
    }
    let files = ctx.items.iter().filter(|i| !i.dir).count();
    let dirs = ctx.items.len() - files - 1;
    let how = method.map(|m| format!(", {}", m.name())).unwrap_or_default();
    println!(
        "Wrote {} ({:?}{}, {} K volume): {} files, {} folders",
        out,
        format,
        how,
        vol_len / 1024,
        files,
        dirs
    );
}

fn ext_of(f: Format) -> &'static str {
    match f {
        Format::Raw => "hfs",
        Format::Dc42 => "image",
        Format::Hda => "hda",
        Format::Cdr => "cdr",
    }
}

/// The finished image to OUT: through METHOD if any, else as is.
fn emit(img: &mut dyn std::io::Read, method: Option<&Method>, level: Option<u8>, out: &str, member: &str, mtime: i64) {
    use std::io::Write;
    let r = match method {
        Some(m) => compress::compress(img, m, level, out, member, mtime),
        None if out == "-" => {
            let mut so = std::io::stdout().lock();
            std::io::copy(img, &mut so).and_then(|_| so.flush())
        }
        None => fs::File::create(out).and_then(|mut f| std::io::copy(img, &mut f).map(|_| ())),
    };
    if let Err(e) = r {
        die(&format!("{}: {}", out, e));
    }
}
