//! HFS+ and HFSX (Mac OS Extended): volume header, extents overflow
//! and catalog B-trees, hard links. Read-only.
//!
//! Ported from NetBSD's sys/fs/hfs/libhfs.c (hfslib_open_volume,
//! hfslib_read_volume_header, hfslib_read_catalog_keyed_record,
//! hfslib_read_extent_record, hfslib_is_private_file,
//! hfslib_get_hardlink) and checked against Apple's TN1150. That code
//! carries this notice:
//!
//! Copyright (c) 2005, 2007 The NetBSD Foundation, Inc.
//! All rights reserved.
//!
//! This code is derived from software contributed to The NetBSD Foundation
//! by Yevgeny Binder and Dieter Baron.
//!
//! Redistribution and use in source and binary forms, with or without
//! modification, are permitted provided that the following conditions
//! are met:
//! 1. Redistributions of source code must retain the above copyright
//!    notice, this list of conditions and the following disclaimer.
//! 2. Redistributions in binary form must reproduce the above copyright
//!    notice, this list of conditions and the following disclaimer in the
//!    documentation and/or other materials provided with the distribution.
//!
//! THIS SOFTWARE IS PROVIDED BY THE NETBSD FOUNDATION, INC. AND CONTRIBUTORS
//! ``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
//! TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
//! PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL THE FOUNDATION OR CONTRIBUTORS
//! BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
//! CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
//! SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
//! INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
//! CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
//! ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
//! POSSIBILITY OF SUCH DAMAGE.

use crate::hfs::{bad, be16, be32, Entry, Extent, Volume, TIMEDIFF};
use std::collections::HashMap;
use std::io;

const ROOT: u32 = 2;
const REC_FOLDER: u16 = 1;
const REC_FILE: u16 = 2;

fn be64(b: &[u8], o: usize) -> u64 {
    (be32(b, o) as u64) << 32 | be32(b, o + 4) as u64
}

/// HFSPlusForkData: logical size, then eight extents at +16.
fn fork(b: &[u8], o: usize) -> (u64, Vec<Extent>) {
    let ext = (0..8)
        .map(|i| Extent { start: be32(b, o + 16 + 8 * i), count: be32(b, o + 20 + 8 * i) })
        .collect();
    (be64(b, o), ext)
}

/// HFSUniStr255 at O: length, then UTF-16BE characters.
fn unistr(b: &[u8], o: usize) -> Option<Vec<u16>> {
    if o + 2 > b.len() {
        return None;
    }
    let n = be16(b, o) as usize;
    if n > 255 || o + 2 + 2 * n > b.len() {
        return None;
    }
    Some((0..n).map(|i| be16(b, o + 2 + 2 * i)).collect())
}

/// The objects NetBSD's hfslib_is_private_file hides, all in the root
/// folder. The first is the hard link store.
fn private_name(u: &[u16]) -> bool {
    const META: &str = "\0\0\0\0HFS+ Private Data";
    [META, ".journal_info_block", ".journal"]
        .iter()
        .any(|p| p.encode_utf16().eq(u.iter().copied()))
}

/// Opens the HFS+ volume whose header V already read into VH.
pub fn open(mut v: Volume, vh: &[u8]) -> io::Result<Volume> {
    v.kind = if be16(vh, 0) == 0x4858 { "HFSX" } else { "HFS+" };
    v.block_size = be32(vh, 40);
    if v.block_size < 512 || v.block_size % 512 != 0 {
        return Err(bad("bad allocation block size"));
    }
    let (xt_size, xt_ext) = fork(vh, 192);
    let (ct_size, ct_ext) = fork(vh, 272);

    let xt = v.read_fork_raw(&xt_ext, xt_size, 3, 0)?;
    let mut overflow = Vec::new();
    Volume::leaves(&xt, true, |k, d| {
        // HFSPlusExtentKey: length, fork type, pad, file id, start block.
        if k.len() >= 12 && d.len() >= 64 {
            let ext = (0..8).map(|i| Extent { start: be32(d, 8 * i), count: be32(d, 8 * i + 4) }).collect();
            overflow.push((k[2], be32(k, 4), be32(k, 8), ext));
        }
        Ok(())
    })?;
    v.overflow = overflow;

    let ct = v.read_fork_raw(&ct_ext, ct_size, 4, 0)?;
    let mut entries = Vec::new();
    let mut meta_dir = 0u32;
    Volume::leaves(&ct, true, |k, d| {
        // HFSPlusCatalogKey: length, parent id, name.
        if k.len() < 8 || d.len() < 2 {
            return Ok(());
        }
        let parent = be32(k, 2);
        let Some(u) = unistr(k, 6) else { return Ok(()) };
        let rt = be16(d, 0);
        if rt != REC_FOLDER && rt != REC_FILE {
            return Ok(()); // threads
        }
        if parent == ROOT && private_name(&u) {
            if rt == REC_FOLDER && d.len() >= 12 && u[0] == 0 {
                meta_dir = be32(d, 8);
            }
            return Ok(());
        }
        let s = String::from_utf16_lossy(&u);
        let mut e = Entry {
            name: s.as_bytes().to_vec(),
            uname: Some(s),
            cnid: 0,
            parent,
            directory: rt == REC_FOLDER,
            // Names are Unicode: no script to count for the volume.
            script: 0,
            data_size: 0,
            rsrc_size: 0,
            type_code: [0; 4],
            creator: [0; 4],
            create_time: 0,
            modify_time: 0,
            data_ext: Vec::new(),
            rsrc_ext: Vec::new(),
        };
        if rt == REC_FOLDER {
            if d.len() < 88 {
                return Ok(());
            }
            e.cnid = be32(d, 8);
        } else {
            if d.len() < 248 {
                return Ok(());
            }
            e.cnid = be32(d, 8);
            e.type_code.copy_from_slice(&d[48..52]);
            e.creator.copy_from_slice(&d[52..56]);
            (e.data_size, e.data_ext) = fork(d, 88);
            (e.rsrc_size, e.rsrc_ext) = fork(d, 168);
            // Hard link: the real file is iNode<N> in the private
            // folder, N in the BSD info's special field.
            if &e.type_code == b"hlnk" && &e.creator == b"hfs+" {
                e.parent = parent;
                e.cnid = be32(d, 44) | 0x8000_0000; // marked: resolved below
            }
        }
        e.create_time = be32(d, 12) as i64 - TIMEDIFF;
        e.modify_time = be32(d, 16) as i64 - TIMEDIFF;
        entries.push(e);
        Ok(())
    })?;
    resolve_hard_links(&mut entries, meta_dir, &ct)?;
    v.entries = entries;
    Ok(v)
}

/// Gives each hard link the forks of its iNode file. The private folder
/// is hidden, so its files are read here from the catalog again.
fn resolve_hard_links(entries: &mut [Entry], meta_dir: u32, ct: &[u8]) -> io::Result<()> {
    if !entries.iter().any(|e| !e.directory && e.cnid & 0x8000_0000 != 0) {
        return Ok(());
    }
    type Inode = (u32, [u8; 8], u64, Vec<Extent>, u64, Vec<Extent>);
    let mut inodes: HashMap<u32, Inode> = HashMap::new();
    if meta_dir != 0 {
        Volume::leaves(ct, true, |k, d| {
            if k.len() < 8 || be32(k, 2) != meta_dir || d.len() < 248 || be16(d, 0) != REC_FILE {
                return Ok(());
            }
            let Some(u) = unistr(k, 6) else { return Ok(()) };
            let name = String::from_utf16_lossy(&u);
            if let Some(n) = name.strip_prefix("iNode").and_then(|n| n.parse::<u32>().ok()) {
                let (ds, de) = fork(d, 88);
                let (rs, re) = fork(d, 168);
                let mut fi = [0u8; 8];
                fi.copy_from_slice(&d[48..56]);
                inodes.insert(n, (be32(d, 8), fi, ds, de, rs, re));
            }
            Ok(())
        })?;
    }
    for e in entries.iter_mut() {
        if e.directory || e.cnid & 0x8000_0000 == 0 {
            continue;
        }
        match inodes.get(&(e.cnid & 0x7FFF_FFFF)) {
            Some((cnid, fi, ds, de, rs, re)) => {
                // The overflow records are filed under the iNode's id.
                e.cnid = *cnid;
                e.data_size = *ds;
                e.data_ext = de.clone();
                e.rsrc_size = *rs;
                e.rsrc_ext = re.clone();
                e.type_code.copy_from_slice(&fi[0..4]);
                e.creator.copy_from_slice(&fi[4..8]);
            }
            None => {
                // Dangling link: list it, empty.
                e.cnid &= 0x7FFF_FFFF;
                e.data_size = 0;
                e.rsrc_size = 0;
            }
        }
    }
    Ok(())
}
