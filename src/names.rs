//! HFS names to Unix path components.
//!
//! Classic Mac OS never converts a name: it draws the bytes in a script.
//! The script is the one in the name's Finder info (fdScript/frScript,
//! bit 7 set), else the system script of the Mac. HFS does not record
//! the system script, so unhfs does what a Mac would do with a guess on
//! top (fewest errors, then most features, like TECSniffTextEncoding):
//!
//!  1. Finder info names a script: use it.
//!  2. Pure ASCII: as is.
//!  3. --encoding NAME: use NAME, no guessing.
//!  4. The volume script (a majority of the flagged names) if it reads
//!     cleanly with a positive score.
//!  5. MacRoman if it reads cleanly.
//!  6. Otherwise the candidate that reads cleanly with the best score;
//!     ties go to the earlier one in SNIFF_ORDER.
//!  7. Nothing reads cleanly: MacRoman.
//!
//! Must match reference/src/macroman.c exactly (docs/NAMES.md).

use crate::macenc::{self, MacEncoding};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cls {
    Other,
    AsciiLetter,
    Latin,
    Cyrillic,
    Greek,
    Arabic,
    Hebrew,
    Thai,
    Cjk,
    Punct,
    DigitSpace,
}

const PUNCT: [u32; 35] = [
    0x00A0, 0x00A1, 0x00A2, 0x00A3, 0x00A5, 0x00A7, 0x00A9, 0x00AA, 0x00AB, 0x00AE, 0x00B0,
    0x00B1, 0x00B5, 0x00B6, 0x00B7, 0x00BA, 0x00BB, 0x00BF, 0x0192, 0x2013, 0x2014, 0x2018,
    0x2019, 0x201C, 0x201D, 0x2020, 0x2022, 0x2026, 0x2030, 0x2039, 0x203A, 0x20AC, 0x2122,
    0x2206, 0xF8FF,
];

const ROMAN_BAD: [u32; 34] = [
    0x00A4, 0x00A8, 0x00AC, 0x00AF, 0x00B4, 0x00B8, 0x0131, 0x02C6, 0x02C7, 0x02D8, 0x02D9,
    0x02DA, 0x02DB, 0x02DC, 0x02DD, 0x03A9, 0x03C0, 0x2021, 0x201A, 0x201E, 0x2044, 0x2202,
    0x220F, 0x2211, 0x221A, 0x221E, 0x222B, 0x2248, 0x2260, 0x2264, 0x2265, 0x25CA, 0xFB01,
    0xFB02,
];

const VOWELS: &str = "αεηιουωάέήίόύώϊϋΐΰΑΕΗΙΟΥΩΆΈΉΊΌΎΏаеёиоуыэюяАЕЁИОУЫЭЮЯіїєІЇЄ";

const FREQ_KOREAN: &str = concat!(
    "이다는의에고하을를가지기사리자로서한대수도아나으인정어시해일게라",
    "장전부국상들마제보구적원주소성생우면동니거내진문요회경만위개관공",
    "신와화물실과무미비세오조연각선발결행계명학설업터프램그래파읽저스",
    "트드바러모음집및안용데치폴더템글꼴확판서록운영체네워크새목차번호",
    "도움말사용자설정입력출력저장열기닫기편집보기창"
);
const FREQ_SIMP: &str = concat!(
    "的一是不了在人有我他这个们中来上大为和国地到以说时要就出会可也你",
    "对生能而子那得于着下自之年过发后作里用道行所然家种事成方多经么去",
    "法学如都同现当没动面起看定天分还进好小部其些主样理心本前开但因只",
    "从想实日者意无力它与长把机十民第公此已工使情明性知全三又关点正业",
    "外将两高间由问很最重并物手应向头文体相见被利什二等产或新己制身果",
    "加西月话合回特代内信表化老给世位次度门任常先海通教儿原东声提立及",
    "比员解水名真论处走义各入几口认条平系气题活更别打女变四神总何电数",
    "安少报才结反受目太量再感建务做接必场件计管期市直资命山金指许统区",
    "保至队形社便空决治展马科司五基书非则听白界达光放强即像难且权思王",
    "象完设式色路记南品住告类求据程北边该交规万取格望觉术领共确传师观",
    "清今切院让识候带导争运改收根干造言联持组每车亲极林服快办议往元英",
    "士证近失转夫令准布始怎存未远叫台单影具字爱击流备连调深商算质团集",
    "百需价花华城石级整离况请技际约示复病息究线似官火断精满支视消越器",
    "容照须九增研写称企八功包片史委查轻易早曾除农找装广显图念六引历首",
    "医局突专费号尽另周较注语仅考落青随选列红响虽推势参希古众构房半节",
    "读阅档案软件版本说明帮助安装卸载驱动程序系统文件夹资料工具字体网络",
    "打印扩展控制面板窗口编辑删除复制粘贴保存退出"
);
const FREQ_TRAD: &str = concat!(
    "的一是不了在人有我他這個們中來上大為和國地到以說時要就出會可也你",
    "對生能而子那得於著下自之年過發後作裡用道行所然家種事成方多經麼去",
    "法學如都同現當沒動面起看定天分還進好小部其些主樣理心本前開但因只",
    "從想實日者意無力它與長把機十民第公此已工使情明性知全三又關點正業",
    "外將兩高間由問很最重並物手應向頭文體相見被利什二等產或新己製身果",
    "加西月話合回特代內信表化老給世位次度門任常先海通教兒原東聲提立及",
    "比員解水名真論處走義各入幾口認條平系氣題活更別打女變四神總何電數",
    "安少報才結反受目太量再感建務做接必場件計管期市直資命山金指許統區",
    "保至隊形社便空決治展馬科司五基書非則聽白界達光放強即像難且權思王",
    "象完設式色路記南品住告類求據程北邊該交規萬取格望覺術領共確傳師觀",
    "清今切院讓識候帶導爭運改收根乾造言聯持組每車親極林服快辦議往元英",
    "士證近失轉夫令準布始怎存未遠叫台單影具字愛擊流備連調深商算質團集",
    "百需價花華城石級整離況請技際約示複病息究線似官火斷精滿支視消越器",
    "容照須九增研寫稱企八功包片史委查輕易早曾除農找裝廣顯圖念六引歷首",
    "醫局突專費號盡另週較注語僅考落青隨選列紅響雖推勢參希古眾構房半節",
    "讀閱檔案軟體版本說明幫助安裝移除驅動程式系統檔案夾資料工具字型網路",
    "列印延伸控制台視窗編輯刪除拷貝貼上儲存結束"
);

fn cls(c: u32) -> Cls {
    if (b'A' as u32..=b'Z' as u32).contains(&c) || (b'a' as u32..=b'z' as u32).contains(&c) {
        return Cls::AsciiLetter;
    }
    if c < 0x80 {
        return if c >= 0x20 && c != 0x7F { Cls::DigitSpace } else { Cls::Other };
    }
    if PUNCT.contains(&c) {
        return Cls::Punct;
    }
    if ((0x00C0..=0x024F).contains(&c) && c != 0x00D7 && c != 0x00F7)
        || (0x1E00..=0x1EFF).contains(&c)
    {
        return Cls::Latin;
    }
    if (0x0400..=0x04FF).contains(&c) {
        return Cls::Cyrillic;
    }
    if (0x0386..=0x03FF).contains(&c) || (0x1F00..=0x1FFF).contains(&c) {
        return Cls::Greek;
    }
    if (0x0600..=0x06FF).contains(&c) || (0xFB50..=0xFDFF).contains(&c) || (0xFE70..=0xFEFF).contains(&c) {
        return Cls::Arabic;
    }
    if (0x0590..=0x05FF).contains(&c) || (0xFB1D..=0xFB4F).contains(&c) {
        return Cls::Hebrew;
    }
    if (0x0E00..=0x0E7F).contains(&c) {
        return Cls::Thai;
    }
    if (0x3000..=0x318F).contains(&c)
        || (0x3400..=0x4DBF).contains(&c)
        || (0x4E00..=0x9FFF).contains(&c)
        || (0xAC00..=0xD7AF).contains(&c)
        || (0xF900..=0xFAFF).contains(&c)
        || (0xFF00..=0xFFEF).contains(&c)
    {
        return Cls::Cjk;
    }
    Cls::Other
}

fn is_letter(k: Cls) -> bool {
    matches!(
        k,
        Cls::AsciiLetter | Cls::Latin | Cls::Cyrillic | Cls::Greek | Cls::Arabic | Cls::Hebrew | Cls::Thai | Cls::Cjk
    )
}

/// 1 upper, -1 lower, 0 caseless; fixed tables for Latin, Cyrillic, Greek.
fn letter_case(c: u32) -> i32 {
    if (b'A' as u32..=b'Z' as u32).contains(&c) {
        return 1;
    }
    if (b'a' as u32..=b'z' as u32).contains(&c) {
        return -1;
    }
    if (0x00C0..=0x00DE).contains(&c) {
        return 1;
    }
    if (0x00DF..=0x00FF).contains(&c) {
        return -1;
    }
    if (0x0100..=0x017F).contains(&c) {
        if c == 0x0130 || c == 0x0178 {
            return 1;
        }
        if c == 0x0131 || c == 0x0138 || c == 0x0149 || c == 0x017F {
            return -1;
        }
        if (0x0139..=0x0148).contains(&c) || (0x0179..=0x017E).contains(&c) {
            return if c & 1 == 1 { 1 } else { -1 };
        }
        return if c & 1 == 1 { -1 } else { 1 };
    }
    if (0x0400..=0x042F).contains(&c) {
        return 1;
    }
    if (0x0430..=0x045F).contains(&c) {
        return -1;
    }
    if (0x0460..=0x04FF).contains(&c) {
        return if c & 1 == 1 { -1 } else { 1 };
    }
    if c == 0x0386 || (0x0388..=0x03AB).contains(&c) {
        return 1;
    }
    if (0x03AC..=0x03CE).contains(&c) {
        return -1;
    }
    0
}

fn is_vowel(c: u32) -> bool {
    VOWELS.chars().any(|v| v as u32 == c)
}

fn in_list(list: &str, c: u32) -> bool {
    list.chars().any(|v| v as u32 == c)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Latin,
    Utf8,
    Cjk,
    Other,
}

struct Cand {
    id: &'static str,
    family: Family,
    letter: Cls,
    common: &'static [(u16, u16)],
    freq: Option<&'static str>,
}

const SNIFF_ORDER: [Cand; 16] = [
    Cand { id: "centeuro", family: Family::Latin, letter: Cls::Latin, common: &[], freq: None },
    Cand { id: "turkish", family: Family::Latin, letter: Cls::Latin, common: &[], freq: None },
    Cand { id: "icelandic", family: Family::Latin, letter: Cls::Latin, common: &[], freq: None },
    Cand { id: "croatian", family: Family::Latin, letter: Cls::Latin, common: &[], freq: None },
    Cand { id: "romanian", family: Family::Latin, letter: Cls::Latin, common: &[], freq: None },
    Cand { id: "utf8", family: Family::Utf8, letter: Cls::Other, common: &[], freq: None },
    Cand {
        id: "japanese",
        family: Family::Cjk,
        letter: Cls::Cjk,
        common: &[(0x829F, 0x82F1), (0x8340, 0x8396), (0x889F, 0x9872), (0x8140, 0x81AC)],
        freq: None,
    },
    Cand {
        id: "chinesetrad",
        family: Family::Cjk,
        letter: Cls::Cjk,
        common: &[(0xA440, 0xC67E), (0xA140, 0xA3BF)],
        freq: Some(FREQ_TRAD),
    },
    Cand {
        id: "chinesesimp",
        family: Family::Cjk,
        letter: Cls::Cjk,
        common: &[(0xB0A1, 0xD7FE), (0xA1A1, 0xA3FE)],
        freq: Some(FREQ_SIMP),
    },
    Cand {
        id: "korean",
        family: Family::Cjk,
        letter: Cls::Cjk,
        common: &[(0xB0A1, 0xC8FE), (0xA1A1, 0xA3FE)],
        freq: Some(FREQ_KOREAN),
    },
    // Scripts whose letters never use bytes 0x80-0x9F come before
    // Cyrillic (uppercase lives there): on a tie, an all-lowercase
    // reading is the likelier mistake.
    Cand { id: "arabic", family: Family::Other, letter: Cls::Arabic, common: &[], freq: None },
    Cand { id: "farsi", family: Family::Other, letter: Cls::Arabic, common: &[], freq: None },
    Cand { id: "hebrew", family: Family::Other, letter: Cls::Hebrew, common: &[], freq: None },
    Cand { id: "thai", family: Family::Other, letter: Cls::Thai, common: &[], freq: None },
    Cand { id: "greek", family: Family::Other, letter: Cls::Greek, common: &[], freq: None },
    Cand { id: "cyrillic", family: Family::Other, letter: Cls::Cyrillic, common: &[], freq: None },
];

/// A decoded reading: code points, raw bytes behind each (0 for the
/// extra code points of a sequence) and where they start.
#[derive(Default)]
struct Reading {
    cp: Vec<u32>,
    units: Vec<usize>,
    offs: Vec<usize>,
}

fn decode_reading(e: &MacEncoding, raw: &[u8]) -> Option<Reading> {
    let mut r = Reading::default();
    let mut i = 0;
    let mut tmp = Vec::new();
    while i < raw.len() {
        let len = if e.is_lead(raw[i]) { 2 } else { 1 };
        if i + len > raw.len() {
            return None;
        }
        tmp.clear();
        e.decode_cps(&raw[i..i + len], &mut tmp)?;
        for (j, &c) in tmp.iter().enumerate() {
            r.units.push(if j == 0 { len } else { 0 });
            r.offs.push(i);
            r.cp.push(c);
        }
        i += len;
    }
    Some(r)
}

fn utf8_reading(s: &[u8]) -> Option<Reading> {
    let mut r = Reading::default();
    let n = s.len();
    let mut i = 0;
    while i < n {
        let mut c = s[i] as u32;
        let extra;
        if c < 0x80 {
            extra = 0;
        } else if (0xC2..=0xDF).contains(&c) {
            extra = 1;
            c &= 0x1F;
        } else if (0xE0..=0xEF).contains(&c) {
            extra = 2;
            c &= 0x0F;
        } else if (0xF0..=0xF4).contains(&c) {
            extra = 3;
            c &= 0x07;
        } else {
            return None;
        }
        if i + extra >= n + if extra > 0 { 0 } else { 1 } {
            return None;
        }
        for j in 1..=extra {
            if s[i + j] & 0xC0 != 0x80 {
                return None;
            }
            c = c << 6 | (s[i + j] & 0x3F) as u32;
        }
        if (extra == 2 && (c < 0x800 || (0xD800..=0xDFFF).contains(&c)))
            || (extra == 3 && !(0x10000..=0x10FFFF).contains(&c))
        {
            return None;
        }
        r.offs.push(i);
        r.units.push(1);
        r.cp.push(c);
        i += extra + 1;
    }
    Some(r)
}

/// None if the reading is not clean, else its score.
fn judge(r: &Reading, raw: &[u8], c: Option<&Cand>, roman: bool) -> Option<i32> {
    let n = r.cp.len();
    let mut score = 0;
    for i in 0..n {
        let ch = r.cp[i];
        let k = cls(ch);
        let prev = if i > 0 { cls(r.cp[i - 1]) } else { Cls::Other };
        let next = if i + 1 < n { cls(r.cp[i + 1]) } else { Cls::Other };

        if k == Cls::Other {
            return None;
        }
        if ch >= 0x80 {
            if roman {
                if ROMAN_BAD.contains(&ch) || (k != Cls::Latin && k != Cls::Punct) {
                    return None;
                }
            } else {
                let c = c.unwrap();
                if c.family != Family::Utf8 && k != Cls::Punct && k != c.letter {
                    return None;
                }
            }
        }
        if k == Cls::Punct
            && is_letter(prev)
            && is_letter(next)
            && ch != 0x2019
            && ch != 0x2018
            && ch != 0x00B7
            && ch != 0x00A0
        {
            return None;
        }
        if ch >= 0x80 && letter_case(ch) == 1 && i > 0 && letter_case(r.cp[i - 1]) == -1 {
            return None;
        }
        if matches!(k, Cls::Cyrillic | Cls::Greek | Cls::Arabic | Cls::Hebrew | Cls::Thai)
            && (prev == Cls::AsciiLetter || next == Cls::AsciiLetter)
        {
            return None;
        }
        // Names carry no Hebrew points, Arabic harakat or tatweel.
        if (0x0591..=0x05C7).contains(&ch) || (0x064B..=0x065F).contains(&ch) || ch == 0x0640 {
            return None;
        }
        // Greek final sigma only ends a word.
        if ch == 0x03C2 && is_letter(next) {
            return None;
        }
        // A Greek or Cyrillic word of 3+ letters needs a vowel.
        if (k == Cls::Greek || k == Cls::Cyrillic) && (i == 0 || cls(r.cp[i - 1]) != k) {
            let mut j = i;
            let mut vowels = 0;
            while j < n && cls(r.cp[j]) == k {
                if is_vowel(r.cp[j]) {
                    vowels += 1;
                }
                j += 1;
            }
            if j - i >= 3 && vowels == 0 {
                return None;
            }
        }
        // A double-byte character whose second byte is an ASCII letter,
        // wedged between ASCII letters: a Latin word misread.
        if r.units[i] == 2
            && i > 0
            && i + 1 < n
            && prev == Cls::AsciiLetter
            && next == Cls::AsciiLetter
            && raw[r.offs[i] + 1].is_ascii_alphabetic()
        {
            return None;
        }
        // score
        if ch >= 0x80 && !roman {
            let c = c.unwrap();
            match c.family {
                Family::Utf8 => score += 2,
                Family::Cjk => {
                    if r.units[i] == 2 {
                        let v = (raw[r.offs[i]] as u16) << 8 | raw[r.offs[i] + 1] as u16;
                        let common = c.common.iter().any(|&(lo, hi)| v >= lo && v <= hi);
                        score += if common { 2 } else { 1 };
                        if let Some(f) = c.freq {
                            if in_list(f, ch) {
                                score += 2;
                            }
                        }
                    }
                }
                _ => {
                    if k == c.letter {
                        score += 1;
                    }
                }
            }
        }
    }
    Some(score)
}

/// Name decoding settings for one run.
pub struct Decoder {
    /// --encoding: script for unflagged names, no guessing.
    pub forced: Option<&'static MacEncoding>,
    /// Majority flagged script of the volume, tried first.
    pub volume: Option<&'static MacEncoding>,
}

impl Decoder {
    fn sniff(&self, raw: &[u8]) -> &'static str {
        if let Some(v) = self.volume {
            for c in SNIFF_ORDER.iter() {
                if c.id == v.id {
                    if let Some(r) = decode_reading(v, raw) {
                        if judge(&r, raw, Some(c), false).unwrap_or(-1) > 0 {
                            return v.id;
                        }
                    }
                }
            }
        }
        if let Some(r) = decode_reading(macenc::roman(), raw) {
            if judge(&r, raw, None, true).is_some() {
                return "roman";
            }
        }
        let mut best = 0;
        let mut pick = "roman";
        for c in SNIFF_ORDER.iter() {
            let r = if c.family == Family::Utf8 {
                utf8_reading(raw)
            } else {
                decode_reading(macenc::by_name(c.id).unwrap(), raw)
            };
            let Some(r) = r else { continue };
            if let Some(s) = judge(&r, raw, Some(c), false) {
                if s > best {
                    best = s;
                    pick = c.id;
                }
            }
        }
        pick
    }

    /// The name as the Mac shows it, and the encoding id used.
    pub fn decode_raw(&self, raw: &[u8], script: u8) -> (String, &'static str) {
        let ascii = raw.iter().all(|&b| b < 0x80);
        if script & 0x80 != 0 {
            if let Some(e) = macenc::by_script((script & 0x7F) as i32) {
                if let Some(s) = e.decode(raw) {
                    return (s, e.id);
                }
            }
        }
        let id = if ascii {
            "roman"
        } else if let Some(f) = self.forced {
            if let Some(s) = f.decode(raw) {
                return (s, f.id);
            }
            "roman"
        } else {
            self.sniff(raw)
        };
        if id == "utf8" {
            return (String::from_utf8(raw.to_vec()).unwrap(), "utf8");
        }
        let e = macenc::by_name(id).unwrap();
        (e.decode(raw).unwrap_or_default(), e.id)
    }

    /// One name to a safe Unix path component.
    pub fn decode_name(&self, raw: &[u8], script: u8) -> (String, &'static str) {
        let (s, id) = self.decode_raw(raw, script);
        (unix_component(&s), id)
    }
}

/// '/' is the Unix separator: show it as U+2215 DIVISION SLASH. Empty,
/// "." and ".." become "__".
pub fn unix_component(s: &str) -> String {
    if s.is_empty() || s == "." || s == ".." {
        return "__".to_string();
    }
    s.replace('/', "\u{2215}")
}
