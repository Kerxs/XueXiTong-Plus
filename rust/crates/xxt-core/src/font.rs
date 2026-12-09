//! 学习通's encrypted question font (api/cxsecret_font.py + font_decoder.py).
//!
//! The page embeds a TTF whose glyphs for common characters are shuffled to other code points.
//! Each glyph is hashed exactly like the Python version (md5 over "{x}{y}{onCurve}" of every
//! point, absolute coordinates) and looked up in the table of the real font.

use crate::error::{Result, TaskError};
use base64::Engine;
use md5::{Digest, Md5};
use once_cell::sync::Lazy;
use std::collections::HashMap;

/// Glyph hash (md5 hex) -> character of the real font. Built from resource/font_map_table.bin:
/// `[count: u32 LE][count code points: u32 LE, ascending][count md5 digests: 16 bytes each]`, the
/// `uniXXXX` entries of resource/font_map_table.json (the source, 1.5 MB of JSON; the other glyph
/// names were never used) in a quarter of the size. `font_table_bin_matches_json` checks the two
/// give the same table and rewrites the .bin with XXTPLUS_REGEN_FONT_TABLE=1.
static TABLE: Lazy<HashMap<String, char>> = Lazy::new(|| table_from_bin(include_bytes!("../resource/font_map_table.bin")));

fn table_from_bin(b: &[u8]) -> HashMap<String, char> {
    let n = b.get(..4).map_or(0, |c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as usize);
    let (codes, digests) = (b.get(4..4 + 4 * n), b.get(4 + 4 * n..4 + 20 * n));
    let (Some(codes), Some(digests)) = (codes, digests) else {
        return HashMap::new();
    };
    codes
        .as_chunks::<4>()
        .0
        .iter()
        .zip(digests.as_chunks::<16>().0)
        .filter_map(|(c, d)| Some((hex::encode(d), char::from_u32(u32::from_le_bytes(*c))?)))
        .collect()
}

/// Glyphs in the font map table (the selftest checks it loaded).
pub fn table_size() -> usize {
    TABLE.len()
}

const KX_FROM: &str = "⼀⼁⼂⼃⼄⼅⼆⼇⼈⼉⼊⼋⼌⼍⼎⼏⼐⼑⼒⼓⼔⼕⼖⼗⼘⼙⼚⼛⼜⼝⼞⼟⼠⼡⼢⼣⼤⼥⼦⼧⼨⼩⼪⼫⼬⼭⼮⼯⼰⼱⼲⼳⼴⼵⼶⼷⼸⼹⼺⼻⼼⼽⼾⼿⽀⽁⽂⽃⽄⽅⽆⽇⽈⽉⽊⽋⽌⽍⽎⽏⽐⽑⽒⽓⽔⽕⽖⽗⽘⽙⽚⽛⽜⽝⽞⽟⽠⽡⽢⽣⽤⽥⽦⽧⽨⽩⽪⽫⽬⽭⽮⽯⽰⽱⽲⽳⽴⽵⽶⽷⽸⽹⽺⽻⽼⽽⽾⽿⾀⾁⾂⾃⾄⾅⾆⾇⾈⾉⾊⾋⾌⾍⾎⾏⾐⾑⾒⾓⾔⾕⾖⾗⾘⾙⾚⾛⾜⾝⾞⾟⾠⾡⾢⾣⾤⾥⾦⾧⾨⾩⾪⾫⾬⾭⾮⾯⾰⾱⾲⾳⾴⾵⾶⾷⾸⾹⾺⾻⾼髙⾽⾾⾿⿀⿁⿂⿃⿄⿅⿆⿇⿈⿉⿊⿋⿌⿍⿎⿏⿐⿑⿒⿓⿔⿕⺠⻬⻩⻢⻜⻅⺟⻓";
const KX_TO: &str = "一丨丶丿乙亅二亠人儿入八冂冖冫几凵刀力勹匕匚匸十卜卩厂厶又口囗土士夂夊夕大女子宀寸小尢尸屮山巛工己巾干幺广廴廾弋弓彐彡彳心戈戶手支攴文斗斤方无日曰月木欠止歹殳毋比毛氏气水火爪父爻爿片牙牛犬玄玉瓜瓦甘生用田疋疒癶白皮皿目矛矢石示禸禾穴立竹米糸缶网羊羽老而耒耳聿肉臣自至臼舌舛舟艮色艸虍虫血行衣襾見角言谷豆豕豸貝赤走足身車辛辰辵邑酉采里金長門阜隶隹雨青非面革韋韭音頁風飛食首香馬骨高高髟鬥鬯鬲鬼魚鳥鹵鹿麥麻黃黍黑黹黽鼎鼓鼠鼻齊齒龍龜龠民齐黄马飞见母长";

static KX: Lazy<HashMap<char, char>> = Lazy::new(|| KX_FROM.chars().zip(KX_TO.chars()).collect());

pub fn translate_kx(text: &str) -> String {
    text.chars().map(|c| *KX.get(&c).unwrap_or(&c)).collect()
}

fn be16(d: &[u8], o: usize) -> Option<u16> {
    d.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}
fn be32(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Hash of one simple glyph ("" for empty / composite glyphs), like `hash_glyph`.
pub fn hash_glyph_data(g: &[u8]) -> Option<String> {
    if g.len() < 10 {
        return Some(String::new());
    }
    let contours = be16(g, 0)? as i16;
    if contours <= 0 {
        return Some(String::new());
    }
    let n = contours as usize;
    let mut ends = Vec::with_capacity(n);
    for i in 0..n {
        ends.push(be16(g, 10 + 2 * i)? as usize);
    }
    let points = ends.last().copied()? + 1;
    let mut o = 10 + 2 * n;
    let ilen = be16(g, o)? as usize;
    o += 2 + ilen;
    let mut flags = Vec::with_capacity(points);
    while flags.len() < points {
        let f = *g.get(o)?;
        o += 1;
        flags.push(f);
        if f & 0x08 != 0 {
            let rep = *g.get(o)?;
            o += 1;
            for _ in 0..rep {
                flags.push(f);
            }
        }
    }
    flags.truncate(points);
    let mut read_axis = |short: u8, same: u8| -> Option<Vec<i32>> {
        let mut out = Vec::with_capacity(points);
        let mut v = 0i32;
        for &f in &flags {
            if f & short != 0 {
                let d = *g.get(o)? as i32;
                o += 1;
                v += if f & same != 0 { d } else { -d };
            } else if f & same == 0 {
                v += be16(g, o)? as i16 as i32;
                o += 2;
            }
            out.push(v);
        }
        Some(out)
    };
    let xs = read_axis(0x02, 0x10)?;
    let ys = read_axis(0x04, 0x20)?;
    let mut s = String::new();
    for i in 0..points {
        s.push_str(&format!("{}{}{}", xs[i], ys[i], flags[i] & 1));
    }
    Some(hex::encode(Md5::digest(s.as_bytes())))
}

/// glyph name ("uni4E00") -> hash, for every "uni…" glyph of the font.
pub fn font_to_map(ttf: &[u8]) -> Result<HashMap<String, String>> {
    let face = ttf_parser::Face::parse(ttf, 0).map_err(|e| TaskError::FontDecode(format!("无法解析字体文件: {e}")))?;
    let raw = face.raw_face();
    let tag = |s: &[u8; 4]| ttf_parser::Tag::from_bytes(s);
    let head = raw
        .table(tag(b"head"))
        .ok_or_else(|| TaskError::FontDecode("字体缺少 head".into()))?;
    let loca = raw
        .table(tag(b"loca"))
        .ok_or_else(|| TaskError::FontDecode("字体缺少 loca".into()))?;
    let glyf = raw
        .table(tag(b"glyf"))
        .ok_or_else(|| TaskError::FontDecode("字体缺少 glyf".into()))?;
    let long = be16(head, 50).unwrap_or(0) == 1;
    let count = face.number_of_glyphs();
    let offset = |i: usize| -> Option<usize> {
        if long {
            be32(loca, 4 * i).map(|v| v as usize)
        } else {
            be16(loca, 2 * i).map(|v| v as usize * 2)
        }
    };
    let mut out = HashMap::new();
    for gid in 0..count {
        let Some(name) = face.glyph_name(ttf_parser::GlyphId(gid)) else {
            continue;
        };
        if !name.starts_with("uni") {
            continue;
        }
        let (Some(a), Some(b)) = (offset(gid as usize), offset(gid as usize + 1)) else {
            continue;
        };
        if b <= a || b > glyf.len() {
            continue;
        }
        if let Some(h) = hash_glyph_data(&glyf[a..b]) {
            if !h.is_empty() {
                out.insert(name.to_string(), h);
            }
        }
    }
    Ok(out)
}

pub fn decrypt(map: &HashMap<String, String>, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let code = format!("uni{:X}", c as u32);
        match map.get(&code).and_then(|h| TABLE.get(h)) {
            Some(real) => out.push(*real),
            None => out.push(c),
        }
    }
    translate_kx(&out)
}

pub struct FontDecoder {
    map: Option<HashMap<String, String>>,
}

impl FontDecoder {
    /// From the page's `<style id="cxSecretStyle">` text.
    pub fn from_style(style_text: &str) -> Self {
        let re = regex::Regex::new(r"base64,([\w\W]+?)'").unwrap();
        let map = (|| -> Result<HashMap<String, String>> {
            let caps = re
                .captures(style_text)
                .ok_or_else(|| TaskError::FontDecode("无法从样式标签中提取字体数据".into()))?;
            let data = base64::engine::general_purpose::STANDARD
                .decode(caps[1].trim())
                .map_err(|e| TaskError::FontDecode(format!("无法解码Base64字体数据: {e}")))?;
            font_to_map(&data)
        })();
        match map {
            Ok(m) => FontDecoder { map: Some(m) },
            Err(e) => {
                warn!("初始化字体映射失败: {}", e);
                FontDecoder { map: None }
            }
        }
    }

    pub fn decode(&self, text: &str) -> Result<String> {
        match &self.map {
            Some(m) => Ok(decrypt(m, text)),
            None => Err(TaskError::FontDecode("字体映射未初始化，无法解码".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How the table was read from the JSON before 1.3.6's size work (serde_json keeps file order;
    /// a later entry with the same hash wins).
    fn table_from_json(text: &str) -> HashMap<String, char> {
        let raw: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text).unwrap();
        let mut out = HashMap::new();
        for (name, hash) in raw {
            let Some(hash) = hash.as_str() else { continue };
            if let Some(hex) = name.strip_prefix("uni") {
                if let Some(c) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                    out.insert(hash.to_string(), c);
                }
            }
        }
        out
    }

    fn table_to_bin(table: &HashMap<String, char>) -> Vec<u8> {
        let mut rows: Vec<(u32, &String)> = table.iter().map(|(h, &c)| (c as u32, h)).collect();
        rows.sort();
        let mut out = (rows.len() as u32).to_le_bytes().to_vec();
        out.extend(rows.iter().flat_map(|(c, _)| c.to_le_bytes()));
        for (_, h) in &rows {
            out.extend(hex::decode(h).unwrap());
        }
        out
    }

    #[test]
    fn font_table_bin_matches_json() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resource");
        let json = table_from_json(&std::fs::read_to_string(root.join("font_map_table.json")).unwrap());
        assert!(json.len() > 20000);
        // every hash is one character: sorting by code point loses nothing
        let mut seen = std::collections::HashSet::new();
        assert!(json.values().all(|c| seen.insert(*c)), "two glyph hashes for one character");
        if std::env::var_os("XXTPLUS_REGEN_FONT_TABLE").is_some() {
            std::fs::write(root.join("font_map_table.bin"), table_to_bin(&json)).unwrap();
        }
        assert_eq!(*TABLE, json);
        assert_eq!(table_to_bin(&TABLE), std::fs::read(root.join("font_map_table.bin")).unwrap());
    }

    #[test]
    fn truncated_table_is_empty_not_a_crash() {
        assert!(table_from_bin(&[]).is_empty());
        assert!(table_from_bin(&[5, 0, 0, 0, 1]).is_empty());
    }
}
