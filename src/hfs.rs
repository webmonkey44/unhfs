//! Read-only HFS (Mac OS Standard) volume reader.
//!
//! Reads the Master Directory Block, the extents overflow B-tree and the
//! catalog B-tree, and fork data. Catalog order is the B-tree leaf
//! order, which is what libhfs's hfs_readdir returns, so the C
//! reference and this reader list children in the same order.

use crate::compress::{self, Source};
use std::io::{self, Read, Seek, SeekFrom};

const TIMEDIFF: i64 = 2_082_844_800;

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}

fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Extent {
    pub start: u16,
    pub count: u16,
}

fn extents3(b: &[u8], o: usize) -> [Extent; 3] {
    let mut e = [Extent::default(); 3];
    for (i, x) in e.iter_mut().enumerate() {
        x.start = be16(b, o + 4 * i);
        x.count = be16(b, o + 4 * i + 2);
    }
    e
}

/// One catalog entry (folder or file).
#[derive(Clone, Debug)]
pub struct Entry {
    /// Raw name bytes, at most 31, cut at the first NUL.
    pub name: Vec<u8>,
    pub cnid: u32,
    pub parent: u32,
    pub directory: bool,
    /// fdScript / frScript (bit 7 = valid).
    pub script: u8,
    pub data_size: u32,
    pub rsrc_size: u32,
    pub type_code: [u8; 4],
    pub creator: [u8; 4],
    /// Mac wall clock as Unix seconds (1904 dates are negative).
    pub create_time: i64,
    pub modify_time: i64,
    pub data_ext: [Extent; 3],
    pub rsrc_ext: [Extent; 3],
}

pub struct Volume {
    file: Source,
    base: u64,
    block_size: u32,
    first_block: u16,
    xt_ext: [Extent; 3],
    xt_size: u32,
    /// Catalog entries in leaf order (thread records left out).
    pub entries: Vec<Entry>,
    /// Extents overflow records: (fork, file id, start block) -> extents.
    overflow: Vec<(u8, u32, u16, [Extent; 3])>,
}

impl Volume {
    /// Opens the HFS volume at byte BASE (LEN bytes) of PATH.
    pub fn open(path: &str, base: u64, len: u64) -> io::Result<Volume> {
        let file = compress::open(path)?;
        // libhfs: "volume is smaller than 800K"
        if len / 512 < 1600 {
            return Err(bad("volume is smaller than 800K"));
        }
        let mut v = Volume {
            file,
            base,
            block_size: 0,
            first_block: 0,
            xt_ext: [Extent::default(); 3],
            xt_size: 0,
            entries: Vec::new(),
            overflow: Vec::new(),
        };
        let mut mdb = [0u8; 512];
        v.read_at(1024, &mut mdb)?;
        if be16(&mdb, 0) != 0x4244 {
            return Err(bad("not a Macintosh HFS volume"));
        }
        v.block_size = be32(&mdb, 20);
        v.first_block = be16(&mdb, 28);
        if v.block_size == 0 || v.block_size % 512 != 0 {
            return Err(bad("bad allocation block size"));
        }
        v.xt_ext = extents3(&mdb, 134);
        v.xt_size = be32(&mdb, 130);
        let ct_ext = extents3(&mdb, 150);
        let ct_size = be32(&mdb, 146);

        // Extents overflow file first: the catalog may need it.
        let xt = v.read_fork_raw(v.xt_ext, v.xt_size, 3, 0)?;
        v.overflow = Self::scan_overflow(&xt)?;
        let ct = v.read_fork_raw(ct_ext, ct_size, 4, 0)?;
        v.entries = Self::scan_catalog(&ct)?;
        Ok(v)
    }

    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(self.base + off))?;
        self.file.read_exact(buf)
    }

    /// Byte offset of allocation block N, relative to the volume.
    fn ablock(&self, n: u32) -> u64 {
        self.first_block as u64 * 512 + n as u64 * self.block_size as u64
    }

    /// Extent list of a fork: the three in the record, then overflow
    /// records keyed by the fork's running block count.
    fn fork_extents(&self, first: [Extent; 3], file_id: u32, fork: u8, size: u32) -> io::Result<Vec<Extent>> {
        let need = (size as u64).div_ceil(self.block_size as u64);
        let mut out: Vec<Extent> = Vec::new();
        let mut have: u64 = 0;
        let mut cur = first;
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
            let start = have as u16;
            match self
                .overflow
                .iter()
                .find(|(f, id, s, _)| *f == fork && *id == file_id && *s == start)
            {
                Some((_, _, _, e)) => cur = *e,
                None => return Err(bad("fork extends past its extents")),
            }
        }
    }

    fn read_extents(&mut self, ext: &[Extent], size: u32) -> io::Result<Vec<u8>> {
        let mut out = vec![0u8; size as usize];
        let mut pos = 0usize;
        for e in ext {
            if pos >= out.len() {
                break;
            }
            let bytes = e.count as usize * self.block_size as usize;
            let n = bytes.min(out.len() - pos);
            let off = self.ablock(e.start as u32);
            self.file.seek(SeekFrom::Start(self.base + off))?;
            self.file.read_exact(&mut out[pos..pos + n])?;
            pos += n;
        }
        if pos < out.len() {
            return Err(bad("short fork"));
        }
        Ok(out)
    }

    fn read_fork_raw(&mut self, first: [Extent; 3], size: u32, file_id: u32, fork: u8) -> io::Result<Vec<u8>> {
        let ext = if file_id == 3 {
            // The extents file cannot overflow into itself.
            let mut v = Vec::new();
            let mut have = 0u64;
            let need = (size as u64).div_ceil(self.block_size as u64);
            for e in first.iter() {
                if have >= need || e.count == 0 {
                    break;
                }
                v.push(*e);
                have += e.count as u64;
            }
            v
        } else {
            self.fork_extents(first, file_id, fork, size)?
        };
        self.read_extents(&ext, size)
    }

    /// Reads one fork of a file entry: 0 = data, 1 = resource.
    pub fn read_fork(&mut self, e: &Entry, fork: u8) -> io::Result<Vec<u8>> {
        let (first, size, ftype) = if fork == 0 {
            (e.data_ext, e.data_size, 0x00)
        } else {
            (e.rsrc_ext, e.rsrc_size, 0xFF)
        };
        let ext = self.fork_extents(first, e.cnid, ftype, size)?;
        self.read_extents(&ext, size)
    }

    /// Walks the leaf chain of a B-tree file and calls F with each
    /// record (key, data).
    fn leaves(tree: &[u8], mut f: impl FnMut(&[u8], &[u8]) -> io::Result<()>) -> io::Result<()> {
        if tree.len() < 512 {
            return Err(bad("B-tree too small"));
        }
        let hdr = &tree[0..512];
        if hdr[8] != 1 {
            return Err(bad("bad B-tree header node"));
        }
        let node_size = be16(hdr, 14 + 18) as usize;
        if node_size != 512 {
            return Err(bad("bad B-tree node size"));
        }
        let mut node = be32(hdr, 14 + 10) as usize; // bthFNode
        let total = be32(hdr, 14 + 22) as usize;
        let mut seen = 0usize;
        while node != 0 {
            seen += 1;
            if seen > total.max(1) || (node + 1) * 512 > tree.len() {
                return Err(bad("bad B-tree leaf chain"));
            }
            let nd = &tree[node * 512..node * 512 + 512];
            if nd[8] != 0xFF {
                return Err(bad("bad B-tree leaf node"));
            }
            let nrec = be16(nd, 10) as usize;
            if nrec > 255 {
                return Err(bad("too many b*-tree node records"));
            }
            for r in 0..nrec {
                let o = be16(nd, 510 - 2 * r) as usize;
                let o2 = be16(nd, 510 - 2 * (r + 1)) as usize;
                if o < 14 || o >= 512 || o2 > 512 - 2 * (nrec + 1) || o2 <= o {
                    return Err(bad("bad B-tree record offset"));
                }
                let klen = nd[o] as usize;
                let dstart = o + ((klen + 2) & !1);
                if dstart > o2 {
                    return Err(bad("bad B-tree key"));
                }
                f(&nd[o..o + 1 + klen], &nd[dstart..o2])?;
            }
            node = be32(nd, 0) as usize;
        }
        Ok(())
    }

    fn scan_overflow(tree: &[u8]) -> io::Result<Vec<(u8, u32, u16, [Extent; 3])>> {
        let mut out = Vec::new();
        Self::leaves(tree, |k, d| {
            if k.len() >= 8 && d.len() >= 12 {
                out.push((k[1], be32(k, 2), be16(k, 6), extents3(d, 0)));
            }
            Ok(())
        })?;
        Ok(out)
    }

    fn scan_catalog(tree: &[u8]) -> io::Result<Vec<Entry>> {
        let mut out = Vec::new();
        Self::leaves(tree, |k, d| {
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
                    data_ext: [Extent::default(); 3],
                    rsrc_ext: [Extent::default(); 3],
                }),
                2 if d.len() >= 102 => out.push(Entry {
                    name,
                    cnid: be32(d, 20),
                    parent,
                    directory: false,
                    script: d[64],
                    data_size: be32(d, 26),
                    rsrc_size: be32(d, 36),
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
