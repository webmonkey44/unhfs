//! Read-only HFS (Mac OS Standard) and HFS+ (Mac OS Extended) reader.
//!
//! Reads the Master Directory Block (or the HFS+ volume header), the
//! extents overflow B-tree and the catalog B-tree, and fork data.
//! Catalog order is the B-tree leaf order, which is what libhfs's
//! hfs_readdir returns, so the C reference and this reader list
//! children in the same order.
//!
//! The HFS+ part is ported from NetBSD's sys/fs/hfs/libhfs.c; see
//! hfsplus.rs for its copyright notice.

use crate::compress::{self, Source};
use std::io::{self, Read, Seek, SeekFrom};

pub(crate) const TIMEDIFF: i64 = 2_082_844_800;

pub(crate) fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}

pub(crate) fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

pub(crate) fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Extent {
    pub start: u32,
    pub count: u32,
}

/// The three 16-bit extents of an HFS record.
fn extents3(b: &[u8], o: usize) -> Vec<Extent> {
    (0..3)
        .map(|i| Extent { start: be16(b, o + 4 * i) as u32, count: be16(b, o + 4 * i + 2) as u32 })
        .collect()
}

/// One catalog entry (folder or file).
#[derive(Clone, Debug)]
pub struct Entry {
    /// Raw name bytes, at most 31, cut at the first NUL. On HFS+ the
    /// name as UTF-8.
    pub name: Vec<u8>,
    /// HFS+ only: the name, decoded from Unicode.
    pub uname: Option<String>,
    pub cnid: u32,
    pub parent: u32,
    pub directory: bool,
    /// fdScript / frScript (bit 7 = valid).
    pub script: u8,
    pub data_size: u64,
    pub rsrc_size: u64,
    pub type_code: [u8; 4],
    pub creator: [u8; 4],
    /// Mac wall clock as Unix seconds (1904 dates are negative).
    pub create_time: i64,
    pub modify_time: i64,
    pub data_ext: Vec<Extent>,
    pub rsrc_ext: Vec<Extent>,
}

/// Extents overflow record: (fork, file id, start block, extents).
pub(crate) type Overflow = (u8, u32, u32, Vec<Extent>);

pub struct Volume {
    pub(crate) file: Source,
    pub(crate) base: u64,
    pub(crate) block_size: u32,
    /// Byte offset of allocation block 0 (HFS: drAlBlSt * 512; HFS+: 0).
    pub(crate) alloc_base: u64,
    /// Catalog entries in leaf order (thread records left out).
    pub entries: Vec<Entry>,
    /// Extents overflow records: (fork, file id, start block) -> extents.
    pub(crate) overflow: Vec<Overflow>,
    /// "HFS" or "HFS+".
    pub kind: &'static str,
}

impl Volume {
    /// Opens the HFS or HFS+ volume at byte BASE (LEN bytes) of PATH. An
    /// HFS volume that wraps an HFS+ one (Mac OS 8.1 and later disks)
    /// opens the HFS+ volume inside.
    pub fn open(path: &str, base: u64, len: u64) -> io::Result<Volume> {
        let file = compress::open(path)?;
        let mut v = Volume {
            file,
            base,
            block_size: 0,
            alloc_base: 0,
            entries: Vec::new(),
            overflow: Vec::new(),
            kind: "HFS",
        };
        let mut mdb = [0u8; 512];
        v.read_at(1024, &mut mdb)?;
        match be16(&mdb, 0) {
            0x4244 => {}
            0x482B | 0x4858 => return crate::hfsplus::open(v, &mdb),
            _ => return Err(bad("not a Macintosh HFS volume")),
        }
        // libhfs: "volume is smaller than 800K"
        if len / 512 < 1600 {
            return Err(bad("volume is smaller than 800K"));
        }
        v.block_size = be32(&mdb, 20);
        v.alloc_base = be16(&mdb, 28) as u64 * 512;
        if v.block_size == 0 || v.block_size % 512 != 0 {
            return Err(bad("bad allocation block size"));
        }
        if be16(&mdb, 124) == 0x482B {
            // drEmbedSigWord: an HFS+ volume sits in drEmbedExtent.
            v.base += v.alloc_base + be16(&mdb, 126) as u64 * v.block_size as u64;
            v.read_at(1024, &mut mdb)?;
            if be16(&mdb, 0) != 0x482B && be16(&mdb, 0) != 0x4858 {
                return Err(bad("no HFS+ volume inside the HFS wrapper"));
            }
            v.alloc_base = 0;
            return crate::hfsplus::open(v, &mdb);
        }
        let xt_ext = extents3(&mdb, 134);
        let xt_size = be32(&mdb, 130) as u64;
        let ct_ext = extents3(&mdb, 150);
        let ct_size = be32(&mdb, 146) as u64;

        // Extents overflow file first: the catalog may need it.
        let xt = v.read_fork_raw(&xt_ext, xt_size, 3, 0)?;
        v.overflow = Self::scan_overflow(&xt)?;
        let ct = v.read_fork_raw(&ct_ext, ct_size, 4, 0)?;
        v.entries = Self::scan_catalog(&ct)?;
        Ok(v)
    }

    pub(crate) fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(self.base + off))?;
        self.file.read_exact(buf)
    }

    /// Byte offset of allocation block N, relative to the volume.
    fn ablock(&self, n: u32) -> u64 {
        self.alloc_base + n as u64 * self.block_size as u64
    }

    /// Extent list of a fork: the ones in the record, then overflow
    /// records keyed by the fork's running block count.
    fn fork_extents(&self, first: &[Extent], file_id: u32, fork: u8, size: u64) -> io::Result<Vec<Extent>> {
        let need = size.div_ceil(self.block_size as u64);
        let mut out: Vec<Extent> = Vec::new();
        let mut have: u64 = 0;
        let mut cur: Vec<Extent> = first.to_vec();
        loop {
            for e in cur.iter() {
                if have >= need {
                    return Ok(out);
                }
                if e.count == 0 {
                    break;
                }
                out.push(*e);
                have += e.count as u64;
            }
            if have >= need {
                return Ok(out);
            }
            // The extents file cannot overflow into itself.
            if file_id == 3 {
                return Err(bad("fork extends past its extents"));
            }
            let start = have as u32;
            match self
                .overflow
                .iter()
                .find(|(f, id, s, _)| *f == fork && *id == file_id && *s == start)
            {
                Some((_, _, _, e)) => cur = e.clone(),
                None => return Err(bad("fork extends past its extents")),
            }
        }
    }

    fn read_extents(&mut self, ext: &[Extent], size: u64) -> io::Result<Vec<u8>> {
        if size > isize::MAX as u64 {
            return Err(bad("fork too large"));
        }
        let mut out = vec![0u8; size as usize];
        let mut pos = 0usize;
        for e in ext {
            if pos >= out.len() {
                break;
            }
            let bytes = e.count as u64 * self.block_size as u64;
            let n = (bytes.min((out.len() - pos) as u64)) as usize;
            let off = self.ablock(e.start);
            self.file.seek(SeekFrom::Start(self.base + off))?;
            self.file.read_exact(&mut out[pos..pos + n])?;
            pos += n;
        }
        if pos < out.len() {
            return Err(bad("short fork"));
        }
        Ok(out)
    }

    pub(crate) fn read_fork_raw(&mut self, first: &[Extent], size: u64, file_id: u32, fork: u8) -> io::Result<Vec<u8>> {
        let ext = self.fork_extents(first, file_id, fork, size)?;
        self.read_extents(&ext, size)
    }

    /// Reads one fork of a file entry: 0 = data, 1 = resource.
    pub fn read_fork(&mut self, e: &Entry, fork: u8) -> io::Result<Vec<u8>> {
        let (first, size, ftype) = if fork == 0 {
            (&e.data_ext, e.data_size, 0x00)
        } else {
            (&e.rsrc_ext, e.rsrc_size, 0xFF)
        };
        self.read_fork_raw(&first.clone(), size, e.cnid, ftype)
    }

    /// Walks the leaf chain of a B-tree file and calls F with each
    /// record (key, data). The key starts at its length field. HFS
    /// keys have a 1-byte length and 512-byte nodes; HFS+ keys have a
    /// 2-byte length (kBTBigKeysMask) and any node size.
    pub(crate) fn leaves(tree: &[u8], plus: bool, mut f: impl FnMut(&[u8], &[u8]) -> io::Result<()>) -> io::Result<()> {
        if tree.len() < 512 {
            return Err(bad("B-tree too small"));
        }
        let hdr = &tree[0..512];
        if hdr[8] != 1 {
            return Err(bad("bad B-tree header node"));
        }
        let ns = be16(hdr, 14 + 18) as usize;
        if (!plus && ns != 512) || (plus && !(512..=32768).contains(&ns)) || ns % 2 != 0 {
            return Err(bad("bad B-tree node size"));
        }
        let mut node = be32(hdr, 14 + 10) as usize; // bthFNode
        let total = be32(hdr, 14 + 22) as usize;
        let mut seen = 0usize;
        while node != 0 {
            seen += 1;
            if seen > total.max(1) || (node + 1) * ns > tree.len() {
                return Err(bad("bad B-tree leaf chain"));
            }
            let nd = &tree[node * ns..node * ns + ns];
            if nd[8] != 0xFF {
                return Err(bad("bad B-tree leaf node"));
            }
            let nrec = be16(nd, 10) as usize;
            if 2 * (nrec + 1) + 14 > ns {
                return Err(bad("too many b*-tree node records"));
            }
            for r in 0..nrec {
                let o = be16(nd, ns - 2 - 2 * r) as usize;
                let o2 = be16(nd, ns - 2 - 2 * (r + 1)) as usize;
                if o < 14 || o >= ns || o2 > ns - 2 * (nrec + 1) || o2 <= o {
                    return Err(bad("bad B-tree record offset"));
                }
                let (kend, dstart) = if plus {
                    if o + 2 > o2 {
                        return Err(bad("bad B-tree key"));
                    }
                    let klen = be16(nd, o) as usize;
                    (o + 2 + klen, o + 2 + klen)
                } else {
                    let klen = nd[o] as usize;
                    (o + 1 + klen, o + ((klen + 2) & !1))
                };
                if dstart > o2 || kend > o2 {
                    return Err(bad("bad B-tree key"));
                }
                f(&nd[o..kend], &nd[dstart..o2])?;
            }
            node = be32(nd, 0) as usize;
        }
        Ok(())
    }

    fn scan_overflow(tree: &[u8]) -> io::Result<Vec<Overflow>> {
        let mut out = Vec::new();
        Self::leaves(tree, false, |k, d| {
            if k.len() >= 8 && d.len() >= 12 {
                out.push((k[1], be32(k, 2), be16(k, 6) as u32, extents3(d, 0)));
            }
            Ok(())
        })?;
        Ok(out)
    }

    fn scan_catalog(tree: &[u8]) -> io::Result<Vec<Entry>> {
        let mut out = Vec::new();
        Self::leaves(tree, false, |k, d| {
            if k.len() < 7 || d.is_empty() {
                return Ok(());
            }
            let parent = be32(k, 2);
            let nlen = (k[6] as usize).min(k.len() - 7).min(31);
            let mut name = k[7..7 + nlen].to_vec();
            if let Some(z) = name.iter().position(|&b| b == 0) {
                name.truncate(z);
            }
            match d[0] {
                1 if d.len() >= 70 => out.push(Entry {
                    name,
                    uname: None,
                    cnid: be32(d, 6),
                    parent,
                    directory: true,
                    script: d[46],
                    data_size: 0,
                    rsrc_size: 0,
                    type_code: [0; 4],
                    creator: [0; 4],
                    create_time: be32(d, 10) as i64 - TIMEDIFF,
                    modify_time: be32(d, 14) as i64 - TIMEDIFF,
                    data_ext: Vec::new(),
                    rsrc_ext: Vec::new(),
                }),
                2 if d.len() >= 102 => out.push(Entry {
                    name,
                    uname: None,
                    cnid: be32(d, 20),
                    parent,
                    directory: false,
                    script: d[64],
                    data_size: be32(d, 26) as u64,
                    rsrc_size: be32(d, 36) as u64,
                    type_code: [d[4], d[5], d[6], d[7]],
                    creator: [d[8], d[9], d[10], d[11]],
                    create_time: be32(d, 44) as i64 - TIMEDIFF,
                    modify_time: be32(d, 48) as i64 - TIMEDIFF,
                    data_ext: extents3(d, 74),
                    rsrc_ext: extents3(d, 86),
                }),
                _ => {}
            }
            Ok(())
        })?;
        Ok(out)
    }
}
