//! Catalog tree with decoded, unique names (reference/src/walk.c).

use crate::hfs::{Entry, Volume};
use crate::macenc;
use crate::names::Decoder;
use std::collections::HashMap;
use std::io;

pub struct Node {
    pub e: Entry,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// Unique Unix name in its folder ("" for the root).
    pub unix_name: String,
    /// Name as the Mac shows it.
    pub mac_name: String,
    pub encoding: &'static str,
}

pub struct Tree {
    pub nodes: Vec<Node>,
    pub dec: Decoder,
}

impl Tree {
    pub fn build(vol: &Volume, forced: Option<&'static macenc::MacEncoding>) -> io::Result<Tree> {
        let mut by_parent: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, e) in vol.entries.iter().enumerate() {
            by_parent.entry(e.parent).or_default().push(i);
        }
        let root = vol
            .entries
            .iter()
            .position(|e| e.cnid == 2 && e.directory)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no root folder"))?;
        let mut t = Tree { nodes: Vec::new(), dec: Decoder { forced, volume: None } };
        // Depth-first copy from the root, children in catalog order.
        let mut stack = vec![(root, None::<usize>)];
        while let Some((ei, parent)) = stack.pop() {
            let id = t.nodes.len();
            t.nodes.push(Node {
                e: vol.entries[ei].clone(),
                parent,
                children: Vec::new(),
                unix_name: String::new(),
                mac_name: String::new(),
                encoding: "roman",
            });
            if let Some(p) = parent {
                t.nodes[p].children.push(id);
            }
            if vol.entries[ei].directory {
                if let Some(kids) = by_parent.get(&vol.entries[ei].cnid) {
                    for &k in kids.iter().rev() {
                        stack.push((k, Some(id)));
                    }
                }
                if t.nodes.len() > 1_000_000 {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "catalog loop"));
                }
            }
        }
        // Children were pushed in pop order: restore catalog order.
        for n in t.nodes.iter_mut() {
            n.children.sort_unstable();
        }
        t.prepare();
        Ok(t)
    }

    /// Volume script (more than half of the flagged names, not Roman;
    /// ties: lower code) and unique names per folder.
    fn prepare(&mut self) {
        let mut count = [0u64; 128];
        let mut total = 0u64;
        for n in &self.nodes {
            if n.e.script & 0x80 != 0 {
                count[(n.e.script & 0x7F) as usize] += 1;
            }
        }
        let mut best = 0usize;
        for (s, &c) in count.iter().enumerate() {
            total += c;
            if c > count[best] {
                best = s;
            }
        }
        if count[best] * 2 <= total {
            best = 0;
        }
        self.dec.volume = if best != 0 { macenc::by_script(best as i32) } else { None };
        for i in 0..self.nodes.len() {
            if self.nodes[i].e.directory {
                self.assign(i);
            }
        }
    }

    /// Unique names in catalog order. A taken name gets "~2", "~3"...
    /// A file with a resource fork also takes "%NAME".
    fn assign(&mut self, dir: usize) {
        let mut used: Vec<String> = Vec::new();
        let kids = self.nodes[dir].children.clone();
        for c in kids {
            let (raw, script, rfork, uname) = {
                let e = &self.nodes[c].e;
                (e.name.clone(), e.script, !e.directory && e.rsrc_size > 0, e.uname.clone())
            };
            let (mac, base, enc) = match uname {
                Some(u) => (u.clone(), crate::names::unix_component(&u), "unicode"),
                None => {
                    let (mac, _) = self.dec.decode_raw(&raw, script);
                    let (base, enc) = self.dec.decode_name(&raw, script);
                    (mac, base, enc)
                }
            };
            let mut name = base.clone();
            let mut k = 1;
            loop {
                let rsrc = format!("%{}", name);
                if !used.contains(&name) && !(rfork && used.contains(&rsrc)) {
                    break;
                }
                k += 1;
                name = format!("{}~{}", base, k);
            }
            used.push(name.clone());
            if rfork {
                used.push(format!("%{}", name));
            }
            let n = &mut self.nodes[c];
            n.unix_name = name;
            n.mac_name = mac;
            n.encoding = enc;
        }
    }

    fn chain(&self, i: usize) -> Vec<usize> {
        let mut v = Vec::new();
        let mut p = Some(i);
        while let Some(x) = p {
            if self.nodes[x].parent.is_none() {
                break;
            }
            v.push(x);
            p = self.nodes[x].parent;
        }
        v.reverse();
        v
    }

    /// Unique names joined with '/' ("" for the root).
    pub fn unix_path(&self, i: usize) -> String {
        self.chain(i).iter().map(|&x| self.nodes[x].unix_name.as_str()).collect::<Vec<_>>().join("/")
    }

    /// ':' then Mac names joined with ':' (":" for the root).
    pub fn mac_path(&self, i: usize) -> String {
        let c = self.chain(i);
        if c.is_empty() {
            return ":".to_string();
        }
        c.iter().map(|&x| format!(":{}", self.nodes[x].mac_name)).collect()
    }

    /// Pre-order walk below the root, as hfs_walk() calls back.
    pub fn walk(&self) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = self.nodes[0].children.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            out.push(i);
            if self.nodes[i].e.directory {
                for &c in self.nodes[i].children.iter().rev() {
                    stack.push(c);
                }
            }
        }
        out
    }
}
