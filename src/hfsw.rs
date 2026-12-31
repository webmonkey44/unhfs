//! Writes a fresh HFS (Mac OS Standard) volume.
//!
//! Layout: boot blocks (empty), MDB at 1024, volume bitmap from sector
//! 3, then allocation blocks: extents file, catalog file, then every
//! fork in catalog order, each in one extent. The alternate MDB is in
//! the second-to-last sector. The catalog B-tree is sorted the way Mac
//! OS compares names (RelString, case-insensitive), with index levels
//! as needed. Output depends only on the input: no clock, no host data.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

const TIMEDIFF: i64 = 2_082_844_800;

/// Mac OS name order (libhfs hfs_charorder, from Apple's RelString).
pub const CHARORDER: [u8; 256] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
    0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f,
    0x20, 0x22, 0x23, 0x28, 0x29, 0x2a, 0x2b, 0x2c, 0x2f, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36,
    0x37, 0x38, 0x39, 0x3a, 0x3b, 0x3c, 0x3d, 0x3e, 0x3f, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46,
    0x47, 0x48, 0x58, 0x5a, 0x5e, 0x60, 0x67, 0x69, 0x6b, 0x6d, 0x73, 0x75, 0x77, 0x79, 0x7b, 0x7f,
    0x8d, 0x8f, 0x91, 0x93, 0x96, 0x98, 0x9f, 0xa1, 0xa3, 0xa5, 0xa8, 0xaa, 0xab, 0xac, 0xad, 0xae,
    0x54, 0x48, 0x58, 0x5a, 0x5e, 0x60, 0x67, 0x69, 0x6b, 0x6d, 0x73, 0x75, 0x77, 0x79, 0x7b, 0x7f,
    0x8d, 0x8f, 0x91, 0x93, 0x96, 0x98, 0x9f, 0xa1, 0xa3, 0xa5, 0xa8, 0xaf, 0xb0, 0xb1, 0xb2, 0xb3,
    0x4c, 0x50, 0x5c, 0x62, 0x7d, 0x81, 0x9a, 0x55, 0x4a, 0x56, 0x4c, 0x4e, 0x50, 0x5c, 0x62, 0x64,
    0x65, 0x66, 0x6f, 0x70, 0x71, 0x72, 0x7d, 0x89, 0x8a, 0x8b, 0x81, 0x83, 0x9c, 0x9d, 0x9e, 0x9a,
    0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0x95, 0xbb, 0xbc, 0xbd, 0xbe, 0xbf, 0xc0, 0x52, 0x85,
    0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xcb, 0x57, 0x8c, 0xcc, 0x52, 0x85,
    0xcd, 0xce, 0xcf, 0xd0, 0xd1, 0xd2, 0xd3, 0x26, 0x27, 0xd4, 0x20, 0x4a, 0x4e, 0x83, 0x87, 0x87,
    0xd5, 0xd6, 0x24, 0x25, 0x2d, 0x2e, 0xd7, 0xd8, 0xa7, 0xd9, 0xda, 0xdb, 0xdc, 0xdd, 0xde, 0xdf,
    0xe0, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xeb, 0xec, 0xed, 0xee, 0xef,
    0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa, 0xfb, 0xfc, 0xfd, 0xfe, 0xff,
];

/// RelString: compare two HFS names as Mac OS does.
pub fn relstring(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    for (x, y) in a.iter().zip(b.iter()) {
        let d = CHARORDER[*x as usize].cmp(&CHARORDER[*y as usize]);
        if d != std::cmp::Ordering::Equal {
            return d;
        }
    }
    a.len().cmp(&b.len())
}

/// Same name to Mac OS (same position in the order).
pub fn same_name(a: &[u8], b: &[u8]) -> bool {
    relstring(a, b) == std::cmp::Ordering::Equal
}

/// Contents of a fork: bytes, or a file read when the volume is written
/// (so a big folder never has to fit in memory).
pub enum Fork {
    Mem(Vec<u8>),
    File(PathBuf, u64),
}

impl Fork {
    pub fn len(&self) -> u64 {
        match self {
            Fork::Mem(v) => v.len() as u64,
            Fork::File(_, n) => *n,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn copy_to(&self, sink: &mut dyn Sink, off: u64) -> io::Result<()> {
        match self {
            Fork::Mem(v) => sink.write_at(off, v),
            Fork::File(p, n) => {
                let mut f = File::open(p)?;
                let mut buf = vec![0u8; 1 << 20];
                let mut done = 0u64;
                while done < *n {
                    let k = ((*n - done) as usize).min(buf.len());
                    f.read_exact(&mut buf[..k])
                        .map_err(|e| io::Error::new(e.kind(), format!("{}: {} (did it change?)", p.display(), e)))?;
                    sink.write_at(off + done, &buf[..k])?;
                    done += k as u64;
                }
                Ok(())
            }
        }
    }
}

/// Where the volume is written: memory or a file.
pub trait Sink {
    /// Called once, first: the volume's size.
    fn set_size(&mut self, len: u64) -> io::Result<()>;
    fn write_at(&mut self, off: u64, b: &[u8]) -> io::Result<()>;
}

impl Sink for Vec<u8> {
    fn set_size(&mut self, len: u64) -> io::Result<()> {
        self.clear();
        self.resize(len as usize, 0);
        Ok(())
    }
    fn write_at(&mut self, off: u64, b: &[u8]) -> io::Result<()> {
        let o = off as usize;
        self[o..o + b.len()].copy_from_slice(b);
        Ok(())
    }
}

/// A file, with the volume starting at byte BASE (after an image
/// header). Unwritten parts read as zeros.
pub struct FileSink {
    pub file: File,
    pub base: u64,
}

impl Sink for FileSink {
    fn set_size(&mut self, len: u64) -> io::Result<()> {
        self.file.set_len(0)?;
        self.file.set_len(self.base + len)
    }
    fn write_at(&mut self, off: u64, b: &[u8]) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(self.base + off))?;
        self.file.write_all(b)
    }
}

/// One folder or file to write. Children of a folder are given by index.
pub struct Item {
    /// Raw HFS name bytes (1..=31).
    pub name: Vec<u8>,
    /// fdScript / frScript.
    pub script: u8,
    pub dir: bool,
    pub children: Vec<usize>,
    pub type_code: [u8; 4],
    pub creator: [u8; 4],
    pub fdflags: u16,
    pub locked: bool,
    /// Mac wall clock as Unix seconds.
    pub create_time: i64,
    pub modify_time: i64,
    pub data: Fork,
    pub rsrc: Fork,
}

impl Item {
    pub fn new_dir(name: Vec<u8>) -> Item {
        Item {
            name,
            script: 0,
            dir: true,
            children: Vec::new(),
            type_code: [0; 4],
            creator: [0; 4],
            fdflags: 0,
            locked: false,
            create_time: 0,
            modify_time: 0,
            data: Fork::Mem(Vec::new()),
            rsrc: Fork::Mem(Vec::new()),
        }
    }
}

pub struct Options {
    /// Volume size in bytes; 0 = smallest that fits (at least 800K).
    pub size: u64,
    /// Extra free space in bytes when size is 0.
    pub free: u64,
    /// Volume attribute bit 15 (software lock), for CDs.
    pub locked: bool,
    /// Item index of the blessed System Folder.
    pub bless: Option<usize>,
    /// Boot blocks (first 1024 bytes of a bootable volume).
    pub boot: Option<Vec<u8>>,
}

fn p16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_be_bytes());
}

fn p32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_be_bytes());
}

fn mac_time(t: i64) -> u32 {
    (t + TIMEDIFF).clamp(0, u32::MAX as i64) as u32
}

fn err(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.to_string())
}

/// A catalog leaf record (key + data), in sort order.
struct Rec {
    parent: u32,
    name: Vec<u8>,
    data: Vec<u8>,
}

fn leaf_bytes(r: &Rec) -> Vec<u8> {
    let mut k = vec![(6 + r.name.len()) as u8, 0];
    k.extend_from_slice(&r.parent.to_be_bytes());
    k.push(r.name.len() as u8);
    k.extend_from_slice(&r.name);
    if k.len() % 2 == 1 {
        k.push(0);
    }
    k.extend_from_slice(&r.data);
    k
}

fn index_bytes(parent: u32, name: &[u8], child: u32) -> Vec<u8> {
    // Index keys are always the maximum length (37).
    let mut k = vec![0x25, 0];
    k.extend_from_slice(&parent.to_be_bytes());
    k.push(name.len() as u8);
    k.extend_from_slice(name);
    k.resize(38, 0);
    k.extend_from_slice(&child.to_be_bytes());
    k
}

/// Packs records into 512-byte nodes. Returns the node bodies (record
/// lists) and, per node, its first record index.
fn pack(recs: &[Vec<u8>]) -> Vec<Vec<usize>> {
    let mut nodes: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut used = 14;
    for (i, r) in recs.iter().enumerate() {
        let need = r.len() + 2;
        if used + need + 2 > 512 && !cur.is_empty() {
            nodes.push(std::mem::take(&mut cur));
            used = 14;
        }
        cur.push(i);
        used += need;
    }
    if !cur.is_empty() {
        nodes.push(cur);
    }
    nodes
}

fn node(kind: u8, height: u8, flink: u32, blink: u32, recs: &[&[u8]]) -> [u8; 512] {
    let mut n = [0u8; 512];
    p32(&mut n, 0, flink);
    p32(&mut n, 4, blink);
    n[8] = kind;
    n[9] = height;
    p16(&mut n, 10, recs.len() as u16);
    let mut off = 14usize;
    for (i, r) in recs.iter().enumerate() {
        n[off..off + r.len()].copy_from_slice(r);
        p16(&mut n, 510 - 2 * i, off as u16);
        off += r.len();
    }
    p16(&mut n, 510 - 2 * recs.len(), off as u16);
    n
}

/// Bits of the node map in the header node and in each map node.
const HEAD_MAP_BITS: u32 = 256 * 8;
const MAP_NODE_BITS: u32 = 492 * 8;

fn set_bits(map: &mut [u8], from: u32, used: u32) {
    for n in from..used.min(from + map.len() as u32 * 8) {
        let k = (n - from) as usize;
        map[k / 8] |= 0x80 >> (k % 8);
    }
}

/// B-tree header node (node 0) with the first part of the node map.
#[allow(clippy::too_many_arguments)]
fn header_node(depth: u16, root: u32, nrecs: u32, first: u32, last: u32, keylen: u16, total: u32, used: u32, flink: u32) -> [u8; 512] {
    let mut h = [0u8; 106];
    p16(&mut h, 0, depth);
    p32(&mut h, 2, root);
    p32(&mut h, 6, nrecs);
    p32(&mut h, 10, first);
    p32(&mut h, 14, last);
    p16(&mut h, 18, 512);
    p16(&mut h, 20, keylen);
    p32(&mut h, 22, total);
    p32(&mut h, 26, total - used);
    let user = [0u8; 128];
    let mut map = [0u8; 256];
    set_bits(&mut map, 0, used);
    node(1, 0, flink, 0, &[&h, &user, &map])
}

/// Builds a whole B-tree file of TOTAL nodes from sorted leaf records.
fn btree(leaves: &[Rec], total: u32) -> io::Result<Vec<u8>> {
    let lrecs: Vec<Vec<u8>> = leaves.iter().map(leaf_bytes).collect();
    let lnodes = pack(&lrecs);
    let mut out: Vec<[u8; 512]> = vec![[0u8; 512]];
    // Leaves are nodes 1..=L.
    let nl = lnodes.len() as u32;
    let mut level: Vec<(u32, u32, Vec<u8>)> = Vec::new(); // (node, parent, name) of first key
    for (k, recs) in lnodes.iter().enumerate() {
        let num = 1 + k as u32;
        let flink = if num < nl { num + 1 } else { 0 };
        let blink = if num > 1 { num - 1 } else { 0 };
        let rs: Vec<&[u8]> = recs.iter().map(|&i| lrecs[i].as_slice()).collect();
        out.push(node(0xFF, 1, flink, blink, &rs));
        let f = &leaves[recs[0]];
        level.push((num, f.parent, f.name.clone()));
    }
    let mut depth: u16 = if nl > 0 { 1 } else { 0 };
    while level.len() > 1 {
        depth += 1;
        let irecs: Vec<Vec<u8>> = level.iter().map(|(n, p, nm)| index_bytes(*p, nm, *n)).collect();
        let inodes = pack(&irecs);
        let base = out.len() as u32;
        let cnt = inodes.len() as u32;
        let mut next = Vec::new();
        for (k, recs) in inodes.iter().enumerate() {
            let num = base + k as u32;
            let flink = if (k as u32) + 1 < cnt { num + 1 } else { 0 };
            let blink = if k > 0 { num - 1 } else { 0 };
            let rs: Vec<&[u8]> = recs.iter().map(|&i| irecs[i].as_slice()).collect();
            out.push(node(0x00, depth as u8, flink, blink, &rs));
            let f = &level[recs[0]];
            next.push((num, f.1, f.2.clone()));
        }
        level = next;
    }
    // Map nodes (kind 2) when the header's map cannot cover every node.
    let nmap = if total > HEAD_MAP_BITS { (total - HEAD_MAP_BITS).div_ceil(MAP_NODE_BITS) } else { 0 };
    let first_map = out.len() as u32;
    let used = first_map + nmap;
    if used > total {
        return Err(err("catalog does not fit its file"));
    }
    for k in 0..nmap {
        let mut m = [0u8; 492];
        set_bits(&mut m, HEAD_MAP_BITS + k * MAP_NODE_BITS, used);
        let flink = if k + 1 < nmap { first_map + k + 1 } else { 0 };
        out.push(node(2, 0, flink, 0, &[&m]));
    }
    let root = level.first().map(|l| l.0).unwrap_or(0);
    let hflink = if nmap > 0 { first_map } else { 0 };
    out[0] = header_node(depth, root, leaves.len() as u32, if nl > 0 { 1 } else { 0 }, nl, 37, total, used, hflink);
    let mut bytes = Vec::with_capacity(total as usize * 512);
    for n in &out {
        bytes.extend_from_slice(n);
    }
    bytes.resize(total as usize * 512, 0);
    Ok(bytes)
}

fn empty_extents(total: u32) -> Vec<u8> {
    let mut b = header_node(0, 0, 0, 0, 0, 7, total, 1, 0).to_vec();
    b.resize(total as usize * 512, 0);
    b
}

fn dinfo_dxinfo(b: &mut [u8], o: usize, it: &Item) {
    // DInfo/FInfo flags at +8; DXInfo/FXInfo script at +16+8.
    p16(b, o + 8, it.fdflags);
    b[o + 16 + 8] = it.script;
}

/// Writes the volume. ITEMS[0] is the root folder (its name is the
/// volume name, at most 27 bytes).
pub fn build(items: &[Item], opt: &Options) -> io::Result<Vec<u8>> {
    let mut v = Vec::new();
    build_into(items, opt, &mut v)?;
    Ok(v)
}

/// Writes the volume into SINK; returns its size.
pub fn build_into(items: &[Item], opt: &Options, sink: &mut dyn Sink) -> io::Result<u64> {
    if items.is_empty() || !items[0].dir {
        return Err(err("no root folder"));
    }
    if items[0].name.is_empty() || items[0].name.len() > 27 {
        return Err(err("volume name must be 1 to 27 bytes"));
    }
    // CNIDs in walk order, children sorted as the catalog sorts them.
    let mut order: Vec<usize> = Vec::new();
    let mut parent_of = vec![usize::MAX; items.len()];
    let mut sorted: Vec<Vec<usize>> = items.iter().map(|it| it.children.clone()).collect();
    for kids in sorted.iter_mut() {
        kids.sort_by(|&a, &b| relstring(&items[a].name, &items[b].name));
        for w in kids.windows(2) {
            if same_name(&items[w[0]].name, &items[w[1]].name) {
                return Err(err("two names in one folder are the same to Mac OS"));
            }
        }
    }
    let mut stack = vec![0usize];
    while let Some(i) = stack.pop() {
        order.push(i);
        for &c in sorted[i].iter().rev() {
            if items[c].name.is_empty() || items[c].name.len() > 31 {
                return Err(err("names must be 1 to 31 bytes"));
            }
            parent_of[c] = i;
            stack.push(c);
        }
    }
    let mut cnid = vec![0u32; items.len()];
    let mut next = 16u32;
    for &i in &order {
        if i == 0 {
            cnid[i] = 2;
        } else {
            cnid[i] = next;
            next += 1;
        }
    }

    // Allocation block size: the smallest multiple of 512 that keeps the
    // block count under 65536.
    let nrec_bytes: u64 = order.iter().map(|&i| 40 + if items[i].dir { 70 + 48 } else { 102 }).sum();
    let mut bs: u64 = 512;
    loop {
        // Catalog nodes: leaves packed ~75% full, plus index and spare.
        let leaf_nodes = nrec_bytes / 380 + 4;
        let cat_nodes = (leaf_nodes + leaf_nodes / 10 + leaf_nodes / MAP_NODE_BITS as u64 + 2).max(8);
        let blocks_needed = |len: u64| len.div_ceil(bs);
        let cat_blocks = (cat_nodes * 512).div_ceil(bs);
        let xt_blocks = 1;
        let mut used = cat_blocks + xt_blocks;
        for &i in &order {
            if !items[i].dir {
                used += blocks_needed(items[i].data.len()) + blocks_needed(items[i].rsrc.len());
            }
        }
        let want = if opt.size > 0 { opt.size } else { ((used * bs + opt.free) + 8192).max(819_200) };
        // Whole 2048-byte units, so the volume also fits CD blocks.
        let sectors = if opt.size > 0 { (want / 512) & !3 } else { want.div_ceil(2048) * 4 };
        let bitmap_sectors = (sectors / (bs / 512)).div_ceil(4096).max(1);
        let nblocks = (sectors - 3 - bitmap_sectors - 2) / (bs / 512);
        if nblocks > 65535 {
            bs += 512;
            continue;
        }
        if used > nblocks {
            if opt.size > 0 {
                return Err(err("files do not fit in the given size"));
            }
            bs += 512;
            continue;
        }
        sink.set_size(sectors * 512)?;
        write(items, &order, &sorted, &parent_of, &cnid, next, bs as u32, sectors, bitmap_sectors, nblocks as u32, cat_blocks as u32, opt, sink)?;
        return Ok(sectors * 512);
    }
}

#[allow(clippy::too_many_arguments)]
fn write(
    items: &[Item],
    order: &[usize],
    sorted: &[Vec<usize>],
    parent_of: &[usize],
    cnid: &[u32],
    next_cnid: u32,
    bs: u32,
    sectors: u64,
    bitmap_sectors: u64,
    nblocks: u32,
    cat_blocks: u32,
    opt: &Options,
    sink: &mut dyn Sink,
) -> io::Result<()> {
    let first_block = (3 + bitmap_sectors) as u16;
    let xt_blocks = 1u32;
    let ablock = |n: u32| first_block as u64 * 512 + n as u64 * bs as u64;

    // Forks, in walk order, one extent each.
    let mut alloc = xt_blocks + cat_blocks;
    let mut ext: Vec<((u16, u16), (u16, u16))> = vec![((0, 0), (0, 0)); items.len()];
    for &i in order {
        let it = &items[i];
        if it.dir {
            continue;
        }
        let mut place = |data: &Fork, sink: &mut dyn Sink| -> io::Result<(u16, u16)> {
            let n = data.len().div_ceil(bs as u64) as u32;
            if n == 0 {
                return Ok((0, 0));
            }
            data.copy_to(sink, ablock(alloc))?;
            let e = (alloc as u16, n as u16);
            alloc += n;
            Ok(e)
        };
        let d = place(&it.data, sink)?;
        let r = place(&it.rsrc, sink)?;
        ext[i] = (d, r);
    }

    // Catalog records.
    let mut recs: Vec<Rec> = Vec::new();
    let (mut files, mut dirs, mut root_files, mut root_dirs) = (0u32, 0u32, 0u16, 0u16);
    for &i in order {
        let it = &items[i];
        let parent = if i == 0 { 1 } else { cnid[parent_of[i]] };
        if i != 0 {
            if it.dir {
                dirs += 1;
            } else {
                files += 1;
            }
            if parent_of[i] == 0 {
                if it.dir {
                    root_dirs += 1;
                } else {
                    root_files += 1;
                }
            }
        }
        if it.dir {
            let mut d = vec![0u8; 70];
            d[0] = 1;
            p16(&mut d, 4, sorted[i].len() as u16);
            p32(&mut d, 6, cnid[i]);
            p32(&mut d, 10, mac_time(it.create_time));
            p32(&mut d, 14, mac_time(it.modify_time));
            dinfo_dxinfo(&mut d, 22, it);
            recs.push(Rec { parent, name: it.name.clone(), data: d });
            // Thread: key (own CNID, ""), data names the parent.
            let mut t = vec![0u8; 46];
            t[0] = 3;
            p32(&mut t, 10, parent);
            t[14] = it.name.len() as u8;
            t[15..15 + it.name.len()].copy_from_slice(&it.name);
            recs.push(Rec { parent: cnid[i], name: Vec::new(), data: t });
        } else {
            let mut d = vec![0u8; 102];
            d[0] = 2;
            d[2] = if it.locked { 1 } else { 0 };
            d[4..8].copy_from_slice(&it.type_code);
            d[8..12].copy_from_slice(&it.creator);
            p16(&mut d, 12, it.fdflags);
            p32(&mut d, 20, cnid[i]);
            let ((ds, dn), (rs, rn)) = ext[i];
            p16(&mut d, 24, ds);
            p32(&mut d, 26, it.data.len() as u32);
            p32(&mut d, 30, dn as u32 * bs);
            p16(&mut d, 34, rs);
            p32(&mut d, 36, it.rsrc.len() as u32);
            p32(&mut d, 40, rn as u32 * bs);
            p32(&mut d, 44, mac_time(it.create_time));
            p32(&mut d, 48, mac_time(it.modify_time));
            d[64] = it.script;
            p16(&mut d, 74, ds);
            p16(&mut d, 76, dn);
            p16(&mut d, 86, rs);
            p16(&mut d, 88, rn);
            recs.push(Rec { parent, name: it.name.clone(), data: d });
        }
    }
    recs.sort_by(|a, b| a.parent.cmp(&b.parent).then_with(|| relstring(&a.name, &b.name)));

    let cat_nodes = cat_blocks * bs / 512;
    let cat = btree(&recs, cat_nodes)?;
    let xt = empty_extents(xt_blocks * bs / 512);
    sink.write_at(ablock(0), &xt)?;
    sink.write_at(ablock(xt_blocks), &cat)?;

    // Volume bitmap.
    let mut bitmap = vec![0u8; bitmap_sectors as usize * 512];
    for b in 0..alloc as usize {
        bitmap[b / 8] |= 0x80 >> (b % 8);
    }
    sink.write_at(3 * 512, &bitmap)?;

    // MDB.
    let root = &items[0];
    let mut m = [0u8; 162];
    p16(&mut m, 0, 0x4244);
    p32(&mut m, 2, mac_time(root.create_time));
    p32(&mut m, 6, mac_time(root.modify_time));
    p16(&mut m, 10, 0x0100 | if opt.locked { 0x8000 } else { 0 });
    p16(&mut m, 12, root_files);
    p16(&mut m, 14, 3);
    p16(&mut m, 16, alloc as u16);
    p16(&mut m, 18, nblocks as u16);
    p32(&mut m, 20, bs);
    p32(&mut m, 24, bs * 4);
    p16(&mut m, 28, first_block);
    p32(&mut m, 30, next_cnid);
    p16(&mut m, 34, (nblocks - alloc) as u16);
    m[36] = root.name.len() as u8;
    m[37..37 + root.name.len()].copy_from_slice(&root.name);
    p32(&mut m, 74, xt_blocks * bs);
    p32(&mut m, 78, cat_blocks * bs);
    p16(&mut m, 82, root_dirs);
    p32(&mut m, 84, files);
    p32(&mut m, 88, dirs);
    p32(&mut m, 130, xt_blocks * bs);
    p16(&mut m, 134, 0);
    p16(&mut m, 136, xt_blocks as u16);
    p32(&mut m, 146, cat_blocks * bs);
    p16(&mut m, 150, xt_blocks as u16);
    p16(&mut m, 152, cat_blocks as u16);
    if let Some(b) = opt.bless {
        if items[b].dir {
            p32(&mut m, 92, cnid[b]);
        }
    }
    if let Some(boot) = &opt.boot {
        let n = boot.len().min(1024);
        sink.write_at(0, &boot[..n])?;
    }
    sink.write_at(1024, &m)?;
    sink.write_at((sectors - 2) * 512, &m)?;
    Ok(())
}
