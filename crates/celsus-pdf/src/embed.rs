//! Embedding a font for new text: a Type0 font with Identity-H encoding, where every character code is the glyph
//! id. Only the glyphs that were used are kept, and a ToUnicode map keeps the text searchable.
//!
//! A font with TrueType outlines goes in as a `CIDFontType2` with its file in `FontFile2`; one with CFF outlines
//! as a `CIDFontType0` with its bare CFF table in `FontFile3`, whose charset leads from the glyph id to the glyph.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::object::{Dict, ObjRef, Object, Stream};
use crate::ttf::TrueType;
use crate::write::Saver;

pub struct FontEmbedder {
    pub font: TrueType,
    used: BTreeMap<u16, String>,
}

fn name(s: &str) -> Object {
    Object::Name(s.as_bytes().to_vec())
}

fn dict(entries: Vec<(&str, Object)>) -> Dict {
    entries
        .into_iter()
        .map(|(k, v)| (k.as_bytes().to_vec(), v))
        .collect()
}

impl FontEmbedder {
    pub fn new(font: TrueType) -> Self {
        FontEmbedder {
            font,
            used: BTreeMap::new(),
        }
    }

    /// Encode text for this font, two bytes per glyph. Characters the font lacks are skipped.
    pub fn encode(&mut self, text: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len() * 2);
        for c in text.chars() {
            if let Some(g) = self.font.glyph(c) {
                self.used.entry(g).or_insert_with(|| c.to_string());
                out.extend_from_slice(&g.to_be_bytes());
            }
        }
        out
    }

    /// Encode one glyph chosen by a shaping engine. `text` is what it stands for (empty for the second and later
    /// glyphs of a cluster), so the page can still be searched and copied.
    pub fn encode_glyph(&mut self, gid: u16, text: &str) -> [u8; 2] {
        let entry = self.used.entry(gid).or_default();
        if entry.is_empty() && !text.is_empty() {
            *entry = text.to_owned();
        }
        gid.to_be_bytes()
    }

    pub fn is_used(&self) -> bool {
        !self.used.is_empty()
    }

    /// Write the font objects, putting the font dictionary at `target` (from [`Saver::reserve`]).
    pub fn write(&self, saver: &mut Saver, base_name: &str, target: ObjRef) {
        let gids: BTreeSet<u16> = self.used.keys().copied().collect();
        let program = self.font.subset(&gids);
        // A subset tag derived from the glyphs, as the specification asks for.
        let hash = gids
            .iter()
            .fold(5381u32, |h, &g| h.wrapping_mul(33) ^ u32::from(g));
        let tag: String = (0..6)
            .map(|i| (b'A' + ((hash >> (i * 5)) % 26) as u8) as char)
            .collect();
        let ps_name: String = base_name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        let full = format!("{tag}+{ps_name}");

        let upem = f64::from(self.font.units_per_em);
        let scale = |v: i16| Object::Int((f64::from(v) * 1000.0 / upem).round() as i64);
        let flags = if self.font.italic { 32 | 64 } else { 32 };
        let cff = self.font.is_cff();
        let file = saver.add(Object::Stream(Stream {
            dict: dict(vec![
                if cff {
                    ("Subtype", name("CIDFontType0C"))
                } else {
                    ("Length1", Object::Int(program.len() as i64))
                },
                ("Filter", name("FlateDecode")),
            ]),
            data: crate::filters::deflate(&program),
        }));
        let b = self.font.bbox;
        let descriptor = saver.add(Object::Dict(dict(vec![
            ("Type", name("FontDescriptor")),
            ("FontName", name(&full)),
            ("Flags", Object::Int(flags)),
            (
                "FontBBox",
                Object::Array(vec![scale(b[0]), scale(b[1]), scale(b[2]), scale(b[3])]),
            ),
            (
                "ItalicAngle",
                Object::Int(if self.font.italic { -12 } else { 0 }),
            ),
            ("Ascent", scale(self.font.ascender)),
            ("Descent", scale(self.font.descender)),
            ("CapHeight", scale(self.font.cap_height)),
            (
                "StemV",
                Object::Int(if self.font.weight >= 600 { 140 } else { 80 }),
            ),
            (
                if cff { "FontFile3" } else { "FontFile2" },
                Object::Ref(file),
            ),
        ])));

        let mut widths = Vec::new();
        for &g in &gids {
            let w = (f64::from(self.font.advance(g)) * 1000.0 / upem).round() as i64;
            widths.push(Object::Int(i64::from(g)));
            widths.push(Object::Array(vec![Object::Int(w)]));
        }
        let system_info = dict(vec![
            ("Registry", Object::String(b"Adobe".to_vec())),
            ("Ordering", Object::String(b"Identity".to_vec())),
            ("Supplement", Object::Int(0)),
        ]);
        let mut cid_font = dict(vec![
            ("Type", name("Font")),
            (
                "Subtype",
                name(if cff { "CIDFontType0" } else { "CIDFontType2" }),
            ),
            ("BaseFont", name(&full)),
            ("CIDSystemInfo", Object::Dict(system_info)),
            ("FontDescriptor", Object::Ref(descriptor)),
            ("W", Object::Array(widths)),
            ("DW", Object::Int(1000)),
        ]);
        // A CFF font finds the glyph of a CID by itself.
        if !cff {
            cid_font.insert(b"CIDToGIDMap".to_vec(), name("Identity"));
        }
        let cid_font = saver.add(Object::Dict(cid_font));

        let mut cmap = String::from(concat!(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n",
            "/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n",
            "/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n",
            "1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n"
        ));
        let entries: Vec<(&u16, &String)> =
            self.used.iter().filter(|(_, t)| !t.is_empty()).collect();
        for chunk in entries.chunks(100) {
            writeln!(cmap, "{} beginbfchar", chunk.len()).unwrap();
            for (g, text) in chunk {
                let hex: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
                writeln!(cmap, "<{g:04X}> <{hex}>").unwrap();
            }
            cmap.push_str("endbfchar\n");
        }
        cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        let to_unicode = saver.add(Object::Stream(Stream {
            dict: dict(vec![("Filter", name("FlateDecode"))]),
            data: crate::filters::deflate(cmap.as_bytes()),
        }));

        saver.set(
            target,
            Object::Dict(dict(vec![
                ("Type", name("Font")),
                ("Subtype", name("Type0")),
                ("BaseFont", name(&full)),
                ("Encoding", name("Identity-H")),
                (
                    "DescendantFonts",
                    Object::Array(vec![Object::Ref(cid_font)]),
                ),
                ("ToUnicode", Object::Ref(to_unicode)),
            ])),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::object::get;

    /// A document with one empty page.
    fn empty() -> Document {
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]>>",
        ];
        let mut out = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            writeln!(out, "{} 0 obj\n{body}\nendobj", i + 1).unwrap();
        }
        let xref = out.len();
        writeln!(out, "xref\n0 4\n0000000000 65535 f ").unwrap();
        for at in offsets {
            writeln!(out, "{at:010} 00000 n ").unwrap();
        }
        writeln!(
            out,
            "trailer\n<</Size 4/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF"
        )
        .unwrap();
        Document::load(out.into_bytes()).unwrap()
    }

    /// What `key` of a dictionary leads to, in the objects written so far.
    fn at(saver: &Saver, dict: &Dict, key: &str) -> Object {
        match get(dict, key) {
            Some(Object::Ref(r)) => saver.get(*r).unwrap(),
            Some(other) => other.clone(),
            None => Object::Null,
        }
    }

    /// The font, its descendant, the descriptor of that one and the font file, as `text` set in `font` writes
    /// them; and the codes of the text.
    fn written(font: TrueType, text: &str) -> (Dict, Dict, Dict, Stream, Vec<u8>) {
        let doc = empty();
        let mut saver = Saver::new(&doc);
        let mut embedder = FontEmbedder::new(font);
        let codes = embedder.encode(text);
        let target = saver.reserve();
        embedder.write(&mut saver, "Sample Font", target);
        let Object::Dict(top) = saver.get(target).unwrap() else {
            panic!("the font is not a dictionary");
        };
        let Some(Object::Array(descendants)) = get(&top, "DescendantFonts") else {
            panic!("no descendant font");
        };
        let Some(Object::Dict(descendant)) = descendants.first().map(|d| match d {
            Object::Ref(r) => saver.get(*r).unwrap(),
            other => other.clone(),
        }) else {
            panic!("the descendant font is not a dictionary");
        };
        let Object::Dict(descriptor) = at(&saver, &descendant, "FontDescriptor") else {
            panic!("no font descriptor");
        };
        let key = ["FontFile2", "FontFile3"]
            .into_iter()
            .find(|k| descriptor.contains_key(k.as_bytes()))
            .expect("a font file");
        let Object::Stream(file) = at(&saver, &descriptor, key) else {
            panic!("the font file is not a stream");
        };
        // The whole of it can be saved and opened again.
        Document::load(saver.save().unwrap()).unwrap();
        (top, descendant, descriptor, file, codes)
    }

    fn name_at<'d>(dict: &'d Dict, key: &str) -> Option<&'d [u8]> {
        get(dict, key).and_then(Object::as_name)
    }

    #[test]
    fn a_cff_font_is_embedded_as_a_cid_font_of_type_0() {
        let data = crate::ttf::opentype_around(&crate::cff::sample(true), b"CFF ");
        let font = TrueType::parse(data).unwrap();
        let (top, descendant, descriptor, file, codes) = written(font, "CA");
        // The codes are glyph ids, as for any font.
        assert_eq!(codes, [0, 3, 0, 1]);
        assert_eq!(name_at(&top, "Subtype"), Some(&b"Type0"[..]));
        assert_eq!(name_at(&top, "Encoding"), Some(&b"Identity-H"[..]));
        assert!(top.contains_key(&b"ToUnicode"[..]));
        assert_eq!(name_at(&descendant, "Subtype"), Some(&b"CIDFontType0"[..]));
        // The font program itself leads from the code to the glyph.
        assert!(!descendant.contains_key(&b"CIDToGIDMap"[..]));
        let Some(Object::Dict(info)) = get(&descendant, "CIDSystemInfo") else {
            panic!("no CIDSystemInfo");
        };
        assert_eq!(
            (
                get(info, "Registry"),
                get(info, "Ordering"),
                get(info, "Supplement")
            ),
            (
                Some(&Object::String(b"Adobe".to_vec())),
                Some(&Object::String(b"Identity".to_vec())),
                Some(&Object::Int(0))
            )
        );
        // Widths by glyph id: 600 for glyph 1, 800 for glyph 3.
        let width = |g: i64, w: i64| [Object::Int(g), Object::Array(vec![Object::Int(w)])];
        assert_eq!(
            get(&descendant, "W"),
            Some(&Object::Array([width(1, 600), width(3, 800)].concat()))
        );
        assert_eq!(name_at(&descriptor, "FontName"), name_at(&top, "BaseFont"));
        assert!(descriptor.contains_key(&b"FontFile3"[..]));
        assert!(!descriptor.contains_key(&b"FontFile2"[..]));
        assert_eq!(name_at(&file.dict, "Subtype"), Some(&b"CIDFontType0C"[..]));
        assert!(!file.dict.contains_key(&b"Length1"[..]));
        // The file is the bare font program, with the two glyphs under the ids they had.
        let program = crate::filters::inflate(&file.data).unwrap();
        let program = crate::cff::Cff::read(&program).unwrap();
        assert_eq!(program.charset(), Some(vec![0, 1, 3]));
    }

    #[test]
    fn a_truetype_font_is_embedded_as_a_cid_font_of_type_2() {
        let Some(data) = [
            "C:\\Windows\\Fonts\\arial.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/Library/Fonts/Arial.ttf",
        ]
        .iter()
        .find_map(|p| std::fs::read(p).ok()) else {
            return;
        };
        let font = TrueType::parse(data).unwrap();
        assert!(!font.is_cff());
        let (top, descendant, descriptor, file, _) = written(font, "Çeviri");
        assert_eq!(name_at(&top, "Encoding"), Some(&b"Identity-H"[..]));
        assert_eq!(name_at(&descendant, "Subtype"), Some(&b"CIDFontType2"[..]));
        assert_eq!(name_at(&descendant, "CIDToGIDMap"), Some(&b"Identity"[..]));
        assert!(descriptor.contains_key(&b"FontFile2"[..]));
        assert!(!descriptor.contains_key(&b"FontFile3"[..]));
        assert!(!file.dict.contains_key(&b"Subtype"[..]));
        // The file is a whole TrueType font, and says how long it is.
        let program = crate::filters::inflate(&file.data).unwrap();
        assert_eq!(
            get(&file.dict, "Length1"),
            Some(&Object::Int(program.len() as i64))
        );
        assert!(!TrueType::parse(program).unwrap().is_cff());
    }
}
