//! Finds the HFS volume inside an image file. Formats, in this order:
//!
//!   DiskCopy 4.2   84-byte header, raw sectors follow
//!   raw            'BD', 'H+' or 'HX' at byte 1024
//!   partitioned    Apple partition map, first Apple_HFS(X) partition
//!                  (hard disk images, hybrid CDs)
//!
//! Matches reference/src/hfs_image.c.

use crate::compress::{self, Source};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

pub struct Located {
    pub off: u64,
    pub len: u64,
    pub kind: &'static str,
}

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}

fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn read_at(f: &mut Source, off: u64, buf: &mut [u8]) -> bool {
    f.seek(SeekFrom::Start(off)).is_ok() && f.read_exact(buf).is_ok()
}

fn sig_at(f: &mut Source, off: u64) -> Option<u16> {
    let mut s = [0u8; 2];
    if read_at(f, off + 1024, &mut s) {
        Some(be16(&s, 0))
    } else {
        None
    }
}

/// HFS, or HFS+ / HFSX ('H+', 'HX').
fn is_hfs_at(f: &mut Source, off: u64) -> bool {
    matches!(sig_at(f, off), Some(0x4244 | 0x482B | 0x4858))
}

fn bad_volume_kind(f: &mut Source, off: u64) -> Option<&'static str> {
    match sig_at(f, off)? {
        0xD2D7 => Some("MFS"),
        _ => None,
    }
}

fn find_apm(f: &mut Source, size: u64) -> Option<(u64, u64)> {
    let mut e = [0u8; 512];
    let mut bs: u32 = 512;
    if read_at(f, 0, &mut e) && be16(&e, 0) == 0x4552 {
        let b = be16(&e, 2) as u32;
        if b == 512 || b == 1024 || b == 2048 || b == 4096 {
            bs = b;
        }
    }
    if !read_at(f, 512, &mut e) || be16(&e, 0) != 0x504D {
        return None;
    }
    let n = be32(&e, 4);
    if n == 0 || n > 256 {
        return None;
    }
    for i in 0..n {
        if !read_at(f, 512 * (i as u64 + 1), &mut e) || be16(&e, 0) != 0x504D {
            return None;
        }
        if &e[48..58] != b"Apple_HFS\0" && &e[48..59] != b"Apple_HFSX\0" {
            continue;
        }
        let start = be32(&e, 8) as u64;
        let count = be32(&e, 12) as u64;
        let lgstart = be32(&e, 80) as u64;
        let datacnt = be32(&e, 84) as u64;
        // Apple CDs say 2048 in the driver descriptor but count the map
        // in 512-byte blocks: try 512 first, then the DDR size.
        let mut u: u64 = 512;
        loop {
            let mut o = start * u;
            let mut l = count * u;
            if datacnt != 0 && lgstart + datacnt <= count {
                o += lgstart * u;
                l = datacnt * u;
            }
            if o < size && is_hfs_at(f, o) {
                if o + l > size {
                    l = size - o;
                }
                return Some((o, l));
            }
            if u == bs as u64 {
                break;
            }
            u = bs as u64;
        }
    }
    None
}

/// Finds the volume, or prints why not (as the C version does).
pub fn locate(path: &str) -> Option<Located> {
    let mut f = match compress::open(path) {
        Ok(f) => f,
        Err(_) => {
            eprintln!("Cannot open {}", path);
            return None;
        }
    };
    let size = f.seek(SeekFrom::End(0)).ok()?;
    let mut h = [0u8; 84];
    if size >= 84
        && read_at(&mut f, 0, &mut h)
        && h[0] <= 63
        && be16(&h, 82) == 0x0100
        && be32(&h, 64) > 0
        && 84 + be32(&h, 64) as u64 + be32(&h, 68) as u64 <= size
        && is_hfs_at(&mut f, 84)
    {
        return Some(Located { off: 84, len: be32(&h, 64) as u64, kind: "DiskCopy 4.2" });
    }
    if is_hfs_at(&mut f, 0) {
        return Some(Located { off: 0, len: size, kind: "raw HFS" });
    }
    if let Some((off, len)) = find_apm(&mut f, size) {
        return Some(Located { off, len, kind: "partitioned" });
    }
    let bad = bad_volume_kind(&mut f, 0).or_else(|| if size >= 84 { bad_volume_kind(&mut f, 84) } else { None });
    match bad {
        Some(k) => eprintln!("{}: {} volumes are not supported", path, k),
        None => eprintln!("{}: no HFS volume found", path),
    }
    None
}

/// --convert: writes the bare volume to OUTPUT.
pub fn convert(input: &str, output: &str) -> bool {
    let Some(loc) = locate(input) else { return false };
    println!("Writing raw HFS volume from {} image...", loc.kind);
    let Ok(mut inp) = compress::open(input) else { return false };
    let Ok(mut out) = File::create(output) else { return false };
    if inp.seek(SeekFrom::Start(loc.off)).is_err() {
        return false;
    }
    let mut left = loc.len;
    let mut buf = vec![0u8; 65536];
    while left > 0 {
        let n = left.min(buf.len() as u64) as usize;
        if inp.read_exact(&mut buf[..n]).is_err() || out.write_all(&buf[..n]).is_err() {
            return false;
        }
        left -= n as u64;
    }
    out.flush().is_ok()
}

/// Image container for a volume written by tohfs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    /// Bare volume (.hfs, .dsk, .raw).
    Raw,
    /// Disk Copy 4.2 (.image, .img, .dc42).
    Dc42,
    /// Apple partition map, 512-byte blocks (.hda, .hdv).
    Hda,
    /// Apple partition map, 2048-byte DDR blocks, as on Apple CDs
    /// (.cdr, .iso, .toast).
    Cdr,
}

impl Format {
    pub fn by_name(s: &str) -> Option<Format> {
        match s.to_ascii_lowercase().as_str() {
            "raw" | "hfs" | "dsk" => Some(Format::Raw),
            "dc42" | "image" | "img" | "diskcopy" => Some(Format::Dc42),
            "hda" | "hdv" | "apm" => Some(Format::Hda),
            "cdr" | "iso" | "toast" | "cd" => Some(Format::Cdr),
            _ => None,
        }
    }

    /// From the output file's extension; raw if unknown.
    pub fn by_path(p: &str) -> Format {
        let p = std::str::from_utf8(crate::compress::strip_suffix(p.as_bytes())).unwrap_or(p);
        let base = p.rsplit('/').next().unwrap_or(p);
        match base.rsplit_once('.') {
            Some((_, ext)) => Format::by_name(ext).unwrap_or(Format::Raw),
            None => Format::Raw,
        }
    }
}

fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_be_bytes());
}

fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_be_bytes());
}

/// Bytes before the volume in FORMAT.
pub fn prefix_len(format: Format) -> u64 {
    match format {
        Format::Raw => 0,
        Format::Dc42 => 84,
        Format::Hda | Format::Cdr => 64 * 512,
    }
}

/// Bytes after the volume in FORMAT.
pub fn suffix_len(format: Format) -> u64 {
    match format {
        Format::Hda | Format::Cdr => 64 * 512,
        _ => 0,
    }
}

/// Wraps a raw volume (length a multiple of 2048) in FORMAT.
pub fn wrap(vol: &[u8], vname: &[u8], format: Format) -> Vec<u8> {
    let mut out = header(vol.len() as u64, dc42_sum(0, vol), vname, format);
    out.extend_from_slice(vol);
    out.resize(out.len() + suffix_len(format) as usize, 0);
    out
}

/// Finishes FORMAT around a volume of VOL_LEN bytes already written to
/// F at prefix_len(format): header, checksum, trailing blocks.
pub fn finish_file(f: &mut File, vol_len: u64, vname: &[u8], format: Format) -> std::io::Result<()> {
    let base = prefix_len(format);
    let mut sum = 0u32;
    if format == Format::Dc42 {
        f.seek(SeekFrom::Start(base))?;
        let mut buf = vec![0u8; 1 << 20];
        let mut left = vol_len;
        while left > 0 {
            let n = left.min(buf.len() as u64) as usize;
            f.read_exact(&mut buf[..n])?;
            sum = dc42_sum(sum, &buf[..n]);
            left -= n as u64;
        }
    }
    let h = header(vol_len, sum, vname, format);
    f.seek(SeekFrom::Start(0))?;
    f.write_all(&h)?;
    f.set_len(base + vol_len + suffix_len(format))?;
    f.flush()
}

/// Disk Copy 4.2 checksum, continued over V (even length).
fn dc42_sum(mut sum: u32, v: &[u8]) -> u32 {
    for w in v.chunks_exact(2) {
        sum = sum.wrapping_add(u16::from_be_bytes([w[0], w[1]]) as u32);
        sum = sum.rotate_right(1);
    }
    sum
}

fn header(vol_len: u64, sum: u32, vname: &[u8], format: Format) -> Vec<u8> {
    match format {
        Format::Raw => Vec::new(),
        Format::Dc42 => dc42(vol_len, sum, vname),
        Format::Hda => apm(vol_len, 512),
        Format::Cdr => apm(vol_len, 2048),
    }
}

fn dc42(vol_len: u64, sum: u32, vname: &[u8]) -> Vec<u8> {
    let mut h = vec![0u8; 84];
    let n = vname.len().min(63);
    h[0] = n as u8;
    h[1..1 + n].copy_from_slice(&vname[..n]);
    put32(&mut h, 64, vol_len as u32);
    put32(&mut h, 72, sum);
    // Disk format: 0 = 400K, 1 = 800K, 2 = 720K, 3 = 1440K; other sizes
    // use 3, as the test disks do.
    let (fmt, byte) = match vol_len {
        409_600 => (0, 0x12),
        819_200 => (1, 0x22),
        737_280 => (2, 0x22),
        _ => (3, 0x22),
    };
    h[80] = fmt;
    h[81] = byte;
    put16(&mut h, 82, 0x0100);
    h
}

/// DDR, map entries in 512-byte blocks 1..3, volume at block 64, then
/// 64 free blocks.
fn apm(vol_len: u64, ddr_block: u32) -> Vec<u8> {
    let vblocks = (vol_len / 512) as u32;
    let total = 64 + vblocks + 64;
    let mut h = vec![0u8; 64 * 512];
    put16(&mut h, 0, 0x4552);
    put16(&mut h, 2, ddr_block as u16);
    put32(&mut h, 4, total * 512 / ddr_block);
    let types: [&[u8]; 3] = [b"Apple_partition_map", b"Apple_HFS", b"Apple_Free"];
    let names: [&[u8]; 3] = [b"Apple", b"Untitled", b"Extra"];
    let start = [1, 64, 64 + vblocks];
    let count = [63, vblocks, 64];
    for i in 0..3 {
        let e = 512 * (i + 1);
        put16(&mut h, e, 0x504D);
        put32(&mut h, e + 4, 3);
        put32(&mut h, e + 8, start[i]);
        put32(&mut h, e + 12, count[i]);
        h[e + 16..e + 16 + names[i].len()].copy_from_slice(names[i]);
        h[e + 48..e + 48 + types[i].len()].copy_from_slice(types[i]);
        put32(&mut h, e + 84, count[i]);
        put32(&mut h, e + 88, if i == 1 { 0x33 } else { 0x03 });
    }
    h
}
