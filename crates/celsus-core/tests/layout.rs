//! Pages that used to come out visibly wrong: entries of a table of contents run together, two texts printed
//! over each other read as one, a translation cut off by the clipping area of the text it replaces.
//!
//! Two of them write a page and need the system's fonts; they are skipped with a note where there are none.

use std::collections::BTreeMap;
use std::path::PathBuf;

use celsus_core::Language;
use celsus_core::extract::extract_page;
use celsus_core::fonts::FontSet;
use celsus_core::render::BookWriter;

/// What the letters of `/F5` are: `A` is the Chinese word for tea, `B` the one for water.
const CHINESE: &str = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapType 2 def \
                       1 begincodespacerange <00> <FF> endcodespacerange \
                       2 beginbfchar <41> <8336> <42> <6C34> endbfchar endcmap end end";

/// A one-page PDF with the given content. `/F1` is Helvetica, `/F2` is Times, `/F3` is a face whose name and
/// flags say nothing, with one width for every character, `/F4` is Times in italics, and `/F5` writes Chinese
/// (see [`CHINESE`]).
fn page(content: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [5 0 R] /Count 1 >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 7 0 R /F4 8 0 R /F5 9 0 R >> >> /Contents 6 0 R >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /c8bf69+Listing /Encoding /WinAnsiEncoding /FirstChar 32 /LastChar 126 /Widths [{}] >>",
            "500 ".repeat(95).trim_end()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Italic >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode 10 0 R >>".to_string(),
        format!("<< /Length {} >>\nstream\n{CHINESE}\nendstream", CHINESE.len()),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for o in offsets {
        pdf.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

/// The text of every block on the page.
fn blocks(content: &str) -> Vec<String> {
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    extracted.layout.blocks.iter().map(|b| b.plain()).collect()
}

const TITLES: [&str; 4] = [
    "Relationships between the contexts",
    "Customers and suppliers in a team",
    "A layer that keeps the model clean",
    "Services that are open to all hosts",
];

/// Lines of nearly the same length, one under the other, with or without a page number at the end of each row.
fn entries(numbers: Option<[&str; 4]>) -> String {
    let mut out = String::new();
    for (i, title) in TITLES.iter().enumerate() {
        let y = 700 - 13 * i;
        out.push_str(&format!("BT /F1 10 Tf 72 {y} Td ({title}) Tj ET\n"));
        if let Some(numbers) = numbers {
            out.push_str(&format!("BT /F1 10 Tf 400 {y} Td ({}) Tj ET\n", numbers[i]));
        }
    }
    out
}

/// The fonts of this machine for a language, or nothing where there are none to write a page with.
fn system_fonts(lang: &Language) -> Option<FontSet> {
    let dir = std::env::var_os("CELSUS_TEST_FONTS_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain([
            PathBuf::from(r"C:\Windows\Fonts"),
            PathBuf::from("/System/Library/Fonts"),
            PathBuf::from("/usr/share/fonts"),
        ])
        .find(|p| p.is_dir())?;
    let fonts = FontSet::for_language(&dir, lang);
    if fonts.is_empty() { None } else { Some(fonts) }
}

#[test]
fn a_page_number_ends_its_entry() {
    // Without the numbers these four lines are a paragraph like any other.
    let plain = blocks(&entries(None));
    assert!(
        plain.iter().any(|b| TITLES.iter().all(|t| b.contains(t))),
        "{plain:?}"
    );
    // With them, each line is an entry of its own and stays beside its number.
    let listed = blocks(&entries(Some(["352", "354", "356", "358"])));
    for title in TITLES {
        assert!(listed.iter().any(|b| b == title), "{title}: {listed:?}");
    }
    // The pages before the first chapter are counted in roman numerals.
    let front = blocks(&entries(Some(["ix", "xi", "xiv", "xix"])));
    for title in TITLES {
        assert!(front.iter().any(|b| b == title), "{title}: {front:?}");
    }
}

#[test]
fn a_table_in_the_next_column_does_not_cut_a_paragraph() {
    // Six lines of a paragraph on the left. On the right, the cells of a table, each a text of its own,
    // stand between its lines in the order of the page.
    let mut content = String::new();
    for i in 0..6 {
        let y = 700 - 13 * i;
        content.push_str(&format!(
            "BT /F1 10 Tf 72 {y} Td ({}) Tj ET
",
            TITLES[i % 4]
        ));
    }
    for (row, y) in [705, 679, 653].into_iter().enumerate() {
        for (column, x) in [330, 390, 450, 510].into_iter().enumerate() {
            let word = ["north", "south", "east", "west"][(row + column) % 4];
            content.push_str(&format!(
                "BT /F1 10 Tf {x} {y} Td ({word}) Tj ET
"
            ));
        }
    }
    let found = blocks(&content);
    assert!(
        found
            .iter()
            .any(|b| b.matches(TITLES[0]).count() == 2 && b.matches(TITLES[1]).count() == 2),
        "{found:?}"
    );
}

#[test]
fn a_word_in_another_type_stays_in_its_line() {
    // A grey label lies on the start of the line. The word set apart further on lies on neither of the two
    // texts: it belongs to the line it was written in, not to the label.
    let found = blocks(
        "BT /F2 10 Tf 0.6 g 70 700 Td (Runtime problems) Tj ET\n\
         BT /F1 10 Tf 72 700 Td 0 g (The interpreter reports ) Tj 0.3 g (not) Tj 0 g ( the error we saw) Tj ET",
    );
    assert!(
        found
            .iter()
            .any(|b| b.contains("reports not the error we saw")),
        "{found:?}"
    );
    assert!(found.iter().any(|b| b == "Runtime problems"), "{found:?}");
}

#[test]
fn a_raised_ending_five_sixths_the_size_belongs_to_its_line() {
    // What a browser prints for 1<sup>st</sup>: the letters raised, and five sixths the size of the text, or a hair more
    // once the sizes have been rounded.
    let found = blocks(
        "BT /F1 12 Tf 72 700 Td (The lease runs from the 1) Tj ET\n\
         BT /F1 10.02 Tf 206.8 704.2 Td (st) Tj ET\n\
         BT /F1 12 Tf 215.2 700 Td ( of April for three years) Tj ET",
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].ends_with("of April for three years"), "{found:?}");
}

/// A line with an index Unicode has no small character for: what a browser prints for E<sub>d</sub>.
const WITH_AN_INDEX: &str = "BT /F1 12 Tf 72 700 Td (Unit elastic: E) Tj ET\n\
     BT /F1 10 Tf 145.4 697 Td (d) Tj ET\n\
     BT /F1 12 Tf 151 700 Td ( is 1 and the revenue does not change) Tj ET";

#[test]
fn an_index_with_no_character_of_its_own_stays_with_its_symbol() {
    let doc = celsus_pdf::Document::load(page(WITH_AN_INDEX)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let found = &extracted.layout.blocks;
    assert_eq!(found.len(), 1, "{:?}", blocks(WITH_AN_INDEX));
    assert_eq!(
        found[0].source(),
        "Unit elastic: E<sub>d</sub> is 1 and the revenue does not change"
    );
    assert_eq!(found[0].inline.len(), 1);
    assert_eq!(found[0].inline[0].shift, -1);
}

#[test]
fn the_full_stop_after_a_formula_is_not_an_exponent() {
    // The lower part of a fraction set into a sentence, 1+e to the power of -x, and after it the full stop
    // of the sentence in the size of the text: raised with the exponent, but no part of it.
    let content = "BT /F1 7 Tf 300 600 Td (1+e) Tj ET\n\
                   BT /F1 5 Tf 312.5 603.5 Td (-x) Tj ET\n\
                   BT /F1 10 Tf 319 603.5 Td (.) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let found: Vec<String> = extracted.layout.blocks.iter().map(|b| b.source()).collect();
    assert!(found.iter().all(|t| !t.contains("<sup")), "{found:?}");
}

#[test]
fn a_title_and_the_smaller_line_under_it_are_two_texts() {
    // The cover of a report: the name of the company, and under it, centred too and a size smaller, what
    // the report is.
    let content = "BT /F1 18 Tf 279.98 600 Td (bean) Tj ET\n\
                   BT /F1 16 Tf 282.21 560 Td (dune) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    assert_eq!(extracted.layout.blocks.len(), 2, "{:?}", blocks(content));
}

#[test]
fn an_address_under_a_paragraph_keeps_its_lines() {
    // A paragraph across the page and under it, in its column, whom the letter is to: short lines, none
    // of which the first word of the next would have fitted on, and still not wrapped text.
    let content = "BT /F2 10 Tf 72 720 Td (Air toxics are emitted from a wide variety of sources, among them the stationary ones and the mobile) Tj ET\n\
                   BT /F2 10 Tf 72 708 Td (ones, and the table under this paragraph gives more information on each of the kinds that are known.) Tj ET\n\
                   BT /F2 10 Tf 72 660 Td (Mr Jonathan P. Silcox) Tj ET\n\
                   BT /F2 10 Tf 72 648 Td (c/o Elderberry Close) Tj ET\n\
                   BT /F2 10 Tf 72 636 Td (Wymondham) Tj ET\n\
                   BT /F2 10 Tf 72 624 Td (Northamptonshire) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let found = &extracted.layout.blocks;
    assert_eq!(found.len(), 2, "{:?}", blocks(content));
    assert!(
        found[1].keeps_lines(),
        "the address was read as a paragraph"
    );
}

#[test]
fn an_index_is_written_lowered_after_the_symbol_in_the_translation() {
    let lang: Language = "tr".parse().unwrap();
    let Some(fonts) = system_fonts(&lang) else {
        eprintln!("no fonts found, skipping");
        return;
    };
    let doc = celsus_pdf::Document::load(page(WITH_AN_INDEX)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let id = extracted.layout.blocks[0].id.clone();
    let mut writer = BookWriter::new(&doc, &fonts);
    let translation = "Birim esneklik: E<sub>d</sub> 1 olur ve gelir değişmez";
    writer
        .translate_page(
            &pages[0],
            &extracted,
            &BTreeMap::from([(id, translation.to_owned())]),
            &lang,
        )
        .unwrap();
    let out = celsus_pdf::Document::load(writer.finish().unwrap()).unwrap();
    let pages = out.pages().unwrap();
    // Read again, the index is where it was said to be: lowered, smaller, right behind its symbol.
    let written = extract_page(&out, &pages[0], 1).unwrap().layout.blocks;
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(written[0].source(), translation);
}

#[test]
fn a_paragraph_set_with_double_spacing_is_one_paragraph() {
    // A typescript: lines of 12 points, 28 points apart, and under them a column of short entries as far apart.
    let found = blocks(
        "BT /F2 12 Tf 72 700 Td (The committee met four times during the year and heard the reports of all) Tj ET\n\
         BT /F2 12 Tf 72 672 Td (its working groups, which had been asked to look into the state of the old) Tj ET\n\
         BT /F2 12 Tf 72 644 Td (buildings and to say what it would cost to repair every one of them before) Tj ET\n\
         BT /F2 12 Tf 72 616 Td (the winter.) Tj ET\n\
         BT /F2 12 Tf 72 540 Td (Roof) Tj ET\n\
         BT /F2 12 Tf 72 512 Td (Walls) Tj ET\n\
         BT /F2 12 Tf 72 484 Td (Floor) Tj ET\n\
         BT /F2 12 Tf 72 456 Td (Doors) Tj ET",
    );
    assert!(
        found[0].starts_with("The committee") && found[0].ends_with("the winter."),
        "{found:?}"
    );
    assert_eq!(found.len(), 5, "{found:?}");
}

#[test]
fn the_lines_of_an_address_stay_lines() {
    // A letter: the address at the right, over paragraphs that fill the measure.
    let content = "BT /F2 10 Tf 320 720 Td (Monsieur Arnold Pelletier) Tj ET\n\
                   BT /F2 10 Tf 320 707 Td (Residence Upper Gardens) Tj ET\n\
                   BT /F2 10 Tf 320 694 Td (Building C, Flat 24) Tj ET\n\
                   BT /F2 10 Tf 72 640 Td (We have received the statement that you sent to us on the eighth of November about the water that) Tj ET\n\
                   BT /F2 10 Tf 72 627 Td (came through the ceiling of your flat, and we thank you for it.) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let found = &extracted.layout.blocks;
    assert_eq!(found.len(), 2, "{:?}", blocks(content));
    assert!(
        found[0].separate_lines,
        "the address was read as running text"
    );
    assert!(!found[1].separate_lines, "the paragraph was read as lines");
}

#[test]
fn a_raised_figure_does_not_break_a_double_spaced_paragraph() {
    // The last line is taller for the figure raised in it, and stands a little lower than the pitch.
    let found = blocks(
        "BT /F2 12 Tf 72 700 Td (The committee met four times during the year and heard the reports of all) Tj ET\n\
         BT /F2 12 Tf 72 672 Td (its working groups, which had been asked to look into the state of the old) Tj ET\n\
         BT /F2 12 Tf 72 641 Td (buildings before the winter.) Tj ET\n\
         BT /F2 12 Tf 72 560 Td (Roof) Tj ET\n\
         BT /F2 12 Tf 72 532 Td (Walls) Tj ET\n\
         BT /F2 12 Tf 72 504 Td (Floor) Tj ET\n\
         BT /F2 12 Tf 72 476 Td (Doors) Tj ET",
    );
    assert!(
        found[0].starts_with("The committee") && found[0].ends_with("the winter."),
        "{found:?}"
    );
}

#[test]
fn a_cell_under_a_paragraph_is_wrapped_text() {
    // A paragraph across the page, and under it the cell of a table: four lines set ragged, far short of the
    // edge the paragraph reaches. On none of them would the first word of the next have fitted.
    let content = "BT /F2 10 Tf 72 720 Td (Air toxics are emitted from a wide variety of sources, among them the stationary ones and the mobile) Tj ET\n\
                   BT /F2 10 Tf 72 708 Td (ones, and the table under this paragraph gives more information on each of the kinds that are known.) Tj ET\n\
                   BT /F2 10 Tf 250 660 Td (Emissions of ten tons a year or) Tj ET\n\
                   BT /F2 10 Tf 250 648 Td (combinations of any one air toxic) Tj ET\n\
                   BT /F2 10 Tf 250 636 Td (pollutant in the area, or twenty) Tj ET\n\
                   BT /F2 10 Tf 250 624 Td (everywhere else.) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let found = &extracted.layout.blocks;
    assert_eq!(found.len(), 2, "{:?}", blocks(content));
    assert!(!found[1].keeps_lines(), "the cell was read as lines");
    assert!(found[1].plain().ends_with("or twenty everywhere else."));
}

#[test]
fn a_narrow_cell_with_a_word_to_a_line_is_wrapped_text() {
    // The same in a narrow column, where a long word takes a line to itself and goes on in small letters.
    let content = "BT /F2 10 Tf 72 720 Td (Air toxics are emitted from a wide variety of sources, among them the stationary ones and the mobile) Tj ET\n\
                   BT /F2 10 Tf 72 708 Td (ones, and the table under this paragraph gives more information on each of the kinds that are known.) Tj ET\n\
                   BT /F2 10 Tf 250 660 Td (From 1 to 60 min, with) Tj ET\n\
                   BT /F2 10 Tf 250 648 Td (autodisconnection) Tj ET\n\
                   BT /F2 10 Tf 250 636 Td (whenever it is done) Tj ET\n\
                   BT /F2 10 Tf 250 624 Td (here.) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let found = &extracted.layout.blocks;
    assert_eq!(found.len(), 2, "{:?}", blocks(content));
    assert!(!found[1].keeps_lines(), "the cell was read as lines");
}

#[test]
fn the_centred_lines_of_a_title_are_not_wrapped_text() {
    // Three lines centred over the text of the page: what the report is, the dates it covers, the year.
    let content = "BT /F1 10 Tf 250 720 Td (Summary by Received Date) Tj ET\n\
                   BT /F1 10 Tf 253 708 Td (07/01/2015 - 03/25/2016) Tj ET\n\
                   BT /F1 10 Tf 280 696 Td (fiscal year) Tj ET\n\
                   BT /F2 10 Tf 72 660 Td (Air toxics are emitted from a wide variety of sources, among them the stationary ones and the mobile) Tj ET\n\
                   BT /F2 10 Tf 72 648 Td (ones, and the table under this paragraph gives more information on each of the kinds that are known.) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let found = &extracted.layout.blocks;
    assert_eq!(found.len(), 2, "{:?}", blocks(content));
    assert!(found[0].keeps_lines(), "the title was read as a paragraph");
}

#[test]
fn the_first_words_of_the_cells_of_a_column_do_not_make_a_column() {
    // Three cells, one under the other, each a paragraph set to a measure that begins with the same word, and
    // after it the wide space of a line stretched to that measure: at one place, cell after cell.
    let cell = |y: f32| {
        format!(
            "BT /F1 10 Tf 300 {y} Td (Cases) Tj ET\n\
             BT /F1 10 Tf 336 {y} Td (of fever were reported from the village) Tj ET\n\
             BT /F1 10 Tf 300 {} Td (and the district team looked into the outbreak) Tj ET\n\
             BT /F1 10 Tf 300 {} Td (and treated all of them there.) Tj ET\n",
            y - 12.0,
            y - 24.0
        )
    };
    let found = blocks(&[700.0, 640.0, 580.0].map(cell).concat());
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(
        found.iter().all(|t| t.starts_with("Cases of fever")),
        "{found:?}"
    );
}

#[test]
fn a_label_of_two_lines_centred_over_its_column_is_one_text() {
    // The head of a table set with wide spacing: two labels of two lines, each line centred over its column,
    // and the rows under them further apart than the lines of a label are.
    let content = "BT /F1 10 Tf 100 600 Td (abandoned) Tj ET\n\
                   BT /F1 10 Tf 113.9 578 Td (pond) Tj ET\n\
                   BT /F1 10 Tf 200 600 Td (enough) Tj ET\n\
                   BT /F1 10 Tf 205.56 578 Td (open) Tj ET\n\
                   BT /F1 10 Tf 100 549 Td (bean) Tj ET\n\
                   BT /F1 10 Tf 200 549 Td (dune) Tj ET\n\
                   BT /F1 10 Tf 100 520 Td (hood) Tj ET\n\
                   BT /F1 10 Tf 200 520 Td (bud) Tj ET\n\
                   BT /F1 10 Tf 100 491 Td (debug) Tj ET\n\
                   BT /F1 10 Tf 200 491 Td (bone) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let found = &extracted.layout.blocks;
    let texts: Vec<String> = found.iter().map(|b| b.plain().replace('\n', " ")).collect();
    assert_eq!(texts.len(), 8, "{texts:?}");
    for label in ["abandoned pond", "enough open"] {
        let b = &found[texts.iter().position(|t| t == label).expect(label)];
        assert_eq!(b.align, celsus_core::layout::Align::Center);
    }
    // The rows stay rows: a cell is not joined to the one under it.
    assert!(texts.contains(&"hood".to_owned()) && texts.contains(&"bud".to_owned()));
}

#[test]
fn a_label_has_the_room_beside_the_short_line_of_its_neighbour() {
    let lang: Language = "fr".parse().unwrap();
    let Some(fonts) = system_fonts(&lang) else {
        eprintln!("no fonts found, skipping");
        return;
    };
    // The head of a table: a label of two lines, the first short and centred over the second, and level
    // with that first line the label of the column before. It may grow up to the short line, not only up
    // to where the long one under it begins.
    let content = "BT /F1 9 Tf 186.25 600 Td (to) Tj ET\n\
                   BT /F1 9 Tf 160 589 Td (Weight of body) Tj ET\n\
                   BT /F1 9 Tf 134 600 Td (No.) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let found = &extracted.layout.blocks;
    assert_eq!(found.len(), 2, "{:?}", blocks(content));
    let translations: BTreeMap<_, _> = found
        .iter()
        .map(|b| {
            let text = if b.plain() == "No." {
                "Nombre".to_owned()
            } else {
                b.source()
            };
            (b.id.clone(), text)
        })
        .collect();
    let mut writer = BookWriter::new(&doc, &fonts);
    let report = writer
        .translate_page(&pages[0], &extracted, &translations, &lang)
        .unwrap();
    let number = found.iter().find(|b| b.plain() == "No.").unwrap();
    let k = report
        .replaced
        .iter()
        .position(|id| id == &number.id)
        .unwrap();
    assert_eq!((report.set[k].size, report.set[k].squeeze), (9.0, 1.0));
}

#[test]
fn the_items_of_a_list_are_no_larger_than_the_paragraph_over_them() {
    let lang: Language = "fr".parse().unwrap();
    let Some(fonts) = system_fonts(&lang) else {
        eprintln!("no fonts found, skipping");
        return;
    };
    // A paragraph, and set in from it the items of a list in the same type, down to the foot of the page.
    // The translation of the paragraph is longer than it has room for: it is set smaller, and the items,
    // which would fit as they are, with it.
    let content = "BT /F2 10 Tf 72 100 Td (Air toxics are emitted from a wide variety of sources, among them the stationary ones and the mobile) Tj ET\n\
                   BT /F2 10 Tf 72 88 Td (ones, and the list under this paragraph gives more information on each of the kinds that are known.) Tj ET\n\
                   78 72 3 3 re f BT /F2 10 Tf 86 70 Td (The stationary sources of the first kind) Tj ET\n\
                   78 54 3 3 re f BT /F2 10 Tf 86 52 Td (The mobile sources of the second kind) Tj ET\n\
                   78 36 3 3 re f BT /F2 10 Tf 86 34 Td (All the others, which are few) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let found = &extracted.layout.blocks;
    assert_eq!(found.len(), 4, "{:?}", blocks(content));
    let translations: BTreeMap<_, _> = found
        .iter()
        .map(|b| {
            let text = if b.lines.len() == 2 {
                format!("{} and they are told apart here with care.", b.source())
            } else {
                b.source().replace("kind", "sort").replace("few", "odd")
            };
            (b.id.clone(), text)
        })
        .collect();
    let mut writer = BookWriter::new(&doc, &fonts);
    let report = writer
        .translate_page(&pages[0], &extracted, &translations, &lang)
        .unwrap();
    let sizes: Vec<f32> = found
        .iter()
        .map(|b| {
            let k = report.replaced.iter().position(|id| id == &b.id).unwrap();
            report.set[k].size
        })
        .collect();
    assert!(sizes[0] < 10.0, "{sizes:?}");
    assert!(
        sizes.iter().all(|s| (s - sizes[0]).abs() < 0.01),
        "{sizes:?}"
    );
}

/// Words that a box painted later lies on are not on the page a reader sees: a slide's note under the cell
/// beside it. They are not read. Under a box of thin paint, a mark made with a highlighter, they are.
#[test]
fn words_under_a_box_painted_later_are_not_read() {
    let texts = |box_: &str, more: &str| -> Vec<String> {
        let content = format!(
            "BT /F1 12 Tf 72 700 Td (Seen by all) Tj ET\n\
             BT /F1 12 Tf 300 700 Td (Hidden note) Tj ET\n{box_}\n\
             BT /F1 12 Tf 300 660 Td (Written later) Tj ET"
        );
        let pdf = String::from_utf8(page(&content))
            .unwrap()
            .replace("/Resources << ", &format!("/Resources << {more} "));
        let pdf = pdf.as_bytes()[..pdf.find("xref\n").unwrap()].to_vec();
        let doc = celsus_pdf::Document::load(pdf).unwrap();
        let pages = doc.pages().unwrap();
        extract_page(&doc, &pages[0], 1)
            .unwrap()
            .layout
            .blocks
            .iter()
            .map(|b| b.plain())
            .collect()
    };
    let lid = "0.8 0.8 0.8 rg 290 640 200 80 re f";
    let read = texts(lid, "");
    assert!(read.iter().any(|t| t == "Seen by all"), "{read:?}");
    assert!(read.iter().any(|t| t == "Written later"), "{read:?}");
    assert!(!read.iter().any(|t| t.contains("Hidden")), "{read:?}");
    // Two boxes side by side that meet in the middle of the words hide them as one does.
    let read = texts(
        "0.8 0.8 0.8 rg 290 640 43 80 re f 0.5 0.5 0.5 rg 333 640 160 80 re f",
        "",
    );
    assert!(!read.iter().any(|t| t.contains("Hidd")), "{read:?}");
    // The same box in thin paint; and one that lies on some of the letters only, which leaves the others.
    let thin = "/ExtGState << /G1 << /ca 0.4 >> >>";
    let read = texts(&format!("q /G1 gs {lid} Q"), thin);
    assert!(read.iter().any(|t| t == "Hidden note"), "{read:?}");
    let read = texts("0.8 0.8 0.8 rg 330 640 200 80 re f", "");
    assert!(read.iter().any(|t| t == "Hidde"), "{read:?}");
}

/// An item of a list that is a few words and a formula has more letters in the fonts of the formula than in
/// its own. The words say what the text looks like: set with serifs, it is written with serifs.
#[test]
fn the_words_of_a_line_give_its_look_not_the_letters_of_its_formula() {
    let serif = |name: &str| {
        let content = "BT /F2 10 Tf 72 700 Td (The adjoint dynamics, ) Tj \
                       /F1 10 Tf (DqtvtutDfqtvtutqtvtut) Tj ET";
        let pdf = String::from_utf8(page(content))
            .unwrap()
            .replace("/BaseFont /Helvetica ", &format!("/BaseFont /{name} "));
        let pdf = pdf.as_bytes()[..pdf.find("xref\n").unwrap()].to_vec();
        let doc = celsus_pdf::Document::load(pdf).unwrap();
        let pages = doc.pages().unwrap();
        extract_page(&doc, &pages[0], 1).unwrap().layout.blocks[0]
            .style
            .serif
    };
    assert!(serif("PYEEEW+CMMI10"));
    // More words in another face than in its own: the line is in that face.
    assert!(!serif("MetaPlusBook"));
}

#[test]
fn roman_at_the_end_of_a_name_is_the_upright_cut_not_a_face_with_serifs() {
    // A page with one line in each of three faces, named as the upright cuts of type families are.
    let serif = |name: &str| {
        let content = "BT /F1 12 Tf 72 700 Td (The upright cut of a family) Tj ET";
        let pdf = String::from_utf8(page(content))
            .unwrap()
            .replace("/BaseFont /Helvetica ", &format!("/BaseFont /{name} "));
        // The file is read without its table of objects, which the longer name put out of place.
        let pdf = pdf.as_bytes()[..pdf.find("xref\n").unwrap()].to_vec();
        let doc = celsus_pdf::Document::load(pdf).unwrap();
        let pages = doc.pages().unwrap();
        extract_page(&doc, &pages[0], 1).unwrap().layout.blocks[0]
            .style
            .serif
    };
    assert!(!serif("MetaPlusBook-Roman"));
    assert!(!serif("HelveticaNeue-Roman"));
    assert!(serif("Times-Roman"));
    assert!(serif("NewCenturySchlbk-Roman"));
    assert!(serif("TimesNewRomanPSMT"));
}

#[test]
fn a_long_table_does_not_hide_the_spacing_of_the_paragraphs() {
    // A report set with wide spacing: a paragraph of five lines, one of three whose last line stands lower for
    // the figure raised in it, and a table with more rows than both have lines, further apart than those.
    let line = |y: f32, text: &str| format!("BT /F2 10.5 Tf 72 {y} Td ({text}) Tj ET\n");
    let full = "The programme reached four hundred and twelve schools in all of the districts of the region";
    let mut content = String::new();
    for k in 0..5 {
        content += &line(740.0 - 21.45 * k as f32, full);
    }
    content += &line(600.0, full);
    content += &line(578.55, full);
    content += &line(
        553.45,
        "and most of the money came from the federal budget.",
    );
    for k in 0..9 {
        content += &line(480.0 - 29.1 * k as f32, "Arzamas");
    }
    let found = blocks(&content);
    assert_eq!(found.len(), 2 + 9, "{found:?}");
    assert_eq!(
        found[1],
        format!("{full} {full} and most of the money came from the federal budget.")
    );
}

#[test]
fn a_label_leaves_fewer_chinese_characters_than_it_has_letters() {
    use celsus_core::pipeline::room;
    let doc = celsus_pdf::Document::load(page(
        "BT /F2 10 Tf 72 700 Td (Annual report of the board) Tj ET",
    ))
    .unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let label = &extracted.layout.blocks[0];
    let (fr, zh): (Language, Language) = ("fr".parse().unwrap(), "zh".parse().unwrap());
    // As many letters as it has and a little more, in a writing as wide as its own.
    assert_eq!(room(label, &fr), Some(26 + 5 + 2));
    // A Chinese character is as wide as two letters.
    let chinese = room(label, &zh).unwrap();
    assert!((12..=18).contains(&chinese), "{chinese}");
    // A name left as it is takes half the room there that its letters would take as Chinese characters.
    assert_eq!(
        celsus_core::pipeline::length_in("Valle Redondo 酒庄", &zh),
        9
    );
    assert_eq!(
        celsus_core::pipeline::length_in("Valle Redondo 酒庄", &fr),
        16
    );
}

#[test]
fn art_under_the_panel_of_a_text_does_not_cut_it() {
    let line = "BT /F1 10 Tf 0 g 72 700 Td (The words of this line run on over the art that lies below it) Tj ET";
    // The dark shape is hidden by the white panel drawn after it, and the line is read whole.
    let hidden = blocks(&format!(
        "0.2 g 200 690 100 40 re f\n1 g 60 600 500 150 re f\n{line}"
    ));
    assert!(
        hidden
            .iter()
            .any(|b| b.contains("run on over the art that lies below")),
        "{hidden:?}"
    );
    // Drawn the other way round the shape is there to see, and what is printed on it is a text of its own.
    let shown = blocks(&format!(
        "1 g 60 600 500 150 re f\n0.2 g 200 690 100 40 re f\n{line}"
    ));
    assert!(
        !shown
            .iter()
            .any(|b| b.contains("run on over the art that lies below")),
        "{shown:?}"
    );
}

#[test]
fn a_step_in_the_baseline_starts_another_text() {
    // Two labels of a drawing, a word's width apart: on one baseline they read as one line.
    let level = blocks(
        "BT /F1 10 Tf 72 700 Td (Input buffer) Tj ET\n\
         BT /F1 10 Tf 132 700 Td (Output buffer) Tj ET",
    );
    assert!(
        level.iter().any(|b| b == "Input buffer Output buffer"),
        "{level:?}"
    );
    // Set a point higher, the second one was placed by itself.
    let stepped = blocks(
        "BT /F1 10 Tf 72 700 Td (Input buffer) Tj ET\n\
         BT /F1 10 Tf 132 701 Td (Output buffer) Tj ET",
    );
    assert!(stepped.iter().any(|b| b == "Input buffer"), "{stepped:?}");
    assert!(stepped.iter().any(|b| b == "Output buffer"), "{stepped:?}");
}

#[test]
fn a_line_alone_on_its_page_keeps_its_size() {
    let lang: Language = "tr".parse().unwrap();
    let Some(fonts) = system_fonts(&lang) else {
        eprintln!("no fonts found, skipping");
        return;
    };
    // Nothing else on the page shows how wide its text area is; the translation is twice as long as the line.
    let source = page("BT /F1 9 Tf 270 60 Td (Printed in Canada) Tj ET");
    let doc = celsus_pdf::Document::load(source).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let block = &extracted.layout.blocks[0];
    let translations = BTreeMap::from([(
        block.id.clone(),
        "Bu kitap Kanada'da basılmıştır".to_string(),
    )]);
    let mut writer = BookWriter::new(&doc, &fonts);
    let report = writer
        .translate_page(&pages[0], &extracted, &translations, &lang)
        .unwrap();
    assert_eq!(report.replaced.len(), 1, "{:?}", report.kept);

    let back = celsus_pdf::Document::load(writer.finish().unwrap()).unwrap();
    let back_pages = back.pages().unwrap();
    let read = extract_page(&back, &back_pages[0], 1).unwrap();
    let sizes: Vec<f32> = read
        .content
        .runs
        .iter()
        .filter(|r| {
            r.glyphs
                .iter()
                .any(|g| g.visible && !g.text.trim().is_empty())
        })
        .map(|r| r.size)
        .collect();
    assert!(!sizes.is_empty(), "the translation was written");
    assert!(sizes.iter().all(|s| (s - 9.0).abs() < 0.1), "{sizes:?}");
    assert_eq!(
        read.layout
            .blocks
            .iter()
            .map(|b| b.lines.len())
            .sum::<usize>(),
        1
    );
}

#[test]
fn the_title_of_an_entry_gives_its_colour() {
    // The dots that lead to the page number are lighter than the title and more than its letters.
    let dots = " .".repeat(40);
    let source = page(&format!(
        "BT /F1 10 Tf 0.1 g 72 700 Td (Getting started) Tj 0.7 g ({dots} ) Tj 0.1 g (12) Tj ET"
    ));
    let doc = celsus_pdf::Document::load(source).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let entry = extracted
        .layout
        .blocks
        .iter()
        .find(|b| b.plain().contains("Getting started"))
        .expect("the entry is read");
    assert!(entry.style.color & 0xff < 0x40, "{:06x}", entry.style.color);
}

#[test]
fn a_face_of_one_width_is_a_listing() {
    let read_text = |font: &str, text: &str| {
        let source = page(&format!("BT /{font} 10 Tf 72 700 Td ({text}) Tj ET"));
        let doc = celsus_pdf::Document::load(source).unwrap();
        let pages = doc.pages().unwrap();
        extract_page(&doc, &pages[0], 1).unwrap().layout.blocks
    };
    let read = |font: &str| read_text(font, "Changes that are not staged for the next commit");
    // The face is known by the widths alone. Sentences typed in it are still sentences, and translated.
    let typed = read("F3");
    assert!(
        typed[0].style.monospace && !typed[0].protected,
        "{:?}",
        typed[0].style
    );
    assert_eq!(typed[0].style.font_name.as_deref(), Some("Listing"));
    // What a program printed is left as it is.
    let listing = read_text("F3", "git commit -m fix_the_build");
    assert!(listing[0].style.monospace && listing[0].protected);
    let prose = read("F1");
    assert!(!prose[0].style.monospace && !prose[0].protected);
}

/// A paragraph of three lines with a title in italics that runs from the first line into the second.
const WITH_A_TITLE: &str = "BT /F2 10 Tf 72 700 Td (The layers are described at length in the second part of the book ) Tj /F4 10 Tf (Domain) Tj ET
BT /F4 10 Tf 72 688 Td (Design) Tj /F2 10 Tf (, which every member of the team should have read before the) Tj ET
BT /F2 10 Tf 72 676 Td (internationalisation of the model begins.) Tj ET";

#[test]
fn words_in_italics_are_set_apart_for_the_translator() {
    let doc = celsus_pdf::Document::load(page(WITH_A_TITLE)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let block = &extracted.layout.blocks[0];
    assert_eq!(
        block.source(),
        "The layers are described at length in the second part of the book <i>Domain Design</i>, which every \
         member of the team should have read before the internationalisation of the model begins."
    );
    assert!(!block.style.italic && block.inline.len() == 1 && block.inline[0].italic);
    // A text in one style has nothing to tell apart.
    assert_eq!(
        blocks("BT /F4 10 Tf 72 700 Td (All of this line is in italics) Tj ET"),
        ["All of this line is in italics"]
    );
}

#[test]
fn words_in_italics_are_written_in_italics() {
    let lang: Language = "tr".parse().unwrap();
    let Some(fonts) = system_fonts(&lang) else {
        eprintln!("no fonts found, skipping");
        return;
    };
    let write = |translation: &str| {
        let doc = celsus_pdf::Document::load(page(WITH_A_TITLE)).unwrap();
        let pages = doc.pages().unwrap();
        let extracted = extract_page(&doc, &pages[0], 1).unwrap();
        let id = extracted.layout.blocks[0].id.clone();
        let mut writer = BookWriter::new(&doc, &fonts);
        writer
            .translate_page(
                &pages[0],
                &extracted,
                &BTreeMap::from([(id, translation.to_owned())]),
                &lang,
            )
            .unwrap();
        let out = celsus_pdf::Document::load(writer.finish().unwrap()).unwrap();
        let pages = out.pages().unwrap();
        extract_page(&out, &pages[0], 1).unwrap().layout.blocks
    };
    let written = write(
        "Katmanlar, ekibin her üyesinin alan modeli üzerindeki çalışma başlamadan önce okuması gereken \
         <i>Alan Tasarımı</i> kitabında anlatılır.",
    );
    assert_eq!(written.len(), 1, "{written:?}");
    if written[0].inline.iter().any(|s| s.italic) {
        assert!(
            written[0].source().contains("<i>Alan Tasarımı</i>"),
            "{}",
            written[0].source()
        );
    } else {
        eprintln!("no italic face found, skipping");
    }
    // Tags that are not in order are left out, and the words are written in the style of the paragraph.
    let plain = write(
        "Katmanlar, ekibin her üyesinin alan modeli üzerindeki çalışma başlamadan önce okuması gereken \
         <i>Alan Tasarımı kitabında anlatılır.",
    );
    assert!(
        plain[0].inline.is_empty() && !plain[0].plain().contains('<'),
        "{}",
        plain[0].source()
    );
}

#[test]
fn a_sign_no_text_face_has_is_borrowed() {
    let lang: Language = "tr".parse().unwrap();
    let Some(fonts) = system_fonts(&lang) else {
        eprintln!("no fonts found, skipping");
        return;
    };
    if !fonts.faces().iter().any(|f| f.symbols) {
        eprintln!("no font of signs found, skipping");
        return;
    }
    // The number in a circle that points back to a line of a listing: the note is translated all the same.
    let source =
        page("BT /F1 10 Tf 72 700 Td (1. The first note explains the command above) Tj ET");
    let doc = celsus_pdf::Document::load(source).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let block = &extracted.layout.blocks[0];
    let translations = BTreeMap::from([(
        block.id.clone(),
        "\u{2460} \u{0130}lk not yukar\u{0131}daki komutu a\u{00e7}\u{0131}klar".to_string(),
    )]);
    let mut writer = BookWriter::new(&doc, &fonts);
    let report = writer
        .translate_page(&pages[0], &extracted, &translations, &lang)
        .unwrap();
    assert_eq!(report.replaced.len(), 1, "{:?}", report.kept);
    assert!(report.kept.is_empty(), "{:?}", report.kept);
}

#[test]
fn texts_printed_over_each_other_are_read_apart() {
    // A label in another font lies on the line, a little to the right: the letters of the two alternate.
    let found = blocks(
        "BT /F1 10 Tf 72 700 Td (The interpreter reports the error) Tj ET\n\
         BT /F2 10 Tf 74 700 Td (Runtime problems are shown here) Tj ET",
    );
    assert!(
        found
            .iter()
            .any(|b| b.contains("The interpreter reports the error")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|b| b.contains("Runtime problems are shown here")),
        "{found:?}"
    );
}

#[test]
fn a_translation_longer_than_the_clipped_original_is_not_cut() {
    let lang: Language = "tr".parse().unwrap();
    let Some(fonts) = system_fonts(&lang) else {
        eprintln!("no fonts found, skipping");
        return;
    };
    // The line is drawn inside a clipping area that is just as high as the line itself.
    let source = page(
        "q 72 694 200 16 re W n\n\
         BT /F1 12 Tf 72 700 Td (A short line of plain text here) Tj ET\n\
         Q",
    );
    let doc = celsus_pdf::Document::load(source).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let block = &extracted.layout.blocks[0];
    let long =
        "Burada daha uzun bir çeviri var ve tek satıra sığmadığı için ikinci bir satıra iniyor";
    let translations = BTreeMap::from([(block.id.clone(), long.to_string())]);
    let mut writer = BookWriter::new(&doc, &fonts);
    let report = writer
        .translate_page(&pages[0], &extracted, &translations, &lang)
        .unwrap();
    assert_eq!(report.replaced.len(), 1, "{:?}", report.kept);

    let back = celsus_pdf::Document::load(writer.finish().unwrap()).unwrap();
    let back_pages = back.pages().unwrap();
    let read = extract_page(&back, &back_pages[0], 1).unwrap();
    let drawn: Vec<_> = read
        .content
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .filter(|g| !g.text.trim().is_empty())
        .collect();
    assert!(drawn.len() > 40, "the translation was written");
    assert!(
        drawn.iter().all(|g| g.visible),
        "part of the translation lies outside the clipping area"
    );
}

#[test]
fn bold_made_by_drawing_twice_is_read_once_and_wiped_whole() {
    // The line is drawn, then drawn again a third of a point to the right, which is how some programs make
    // bold. A third copy lies under a clip that only lets its lower edge show.
    let content = "BT /F1 10 Tf 72 700 Td (Doug Toreen, Renville County) Tj ET\n\
         BT /F1 10 Tf 72.3 700 Td (Doug Toreen, Renville County) Tj ET\n\
         q 0 0 612 697 re W n BT /F1 10 Tf 72 700 Td (Doug Toreen, Renville County) Tj ET Q";
    let found = blocks(content);
    assert_eq!(found, vec!["Doug Toreen, Renville County".to_string()]);

    let lang: Language = "tr".parse().unwrap();
    let Some(fonts) = system_fonts(&lang) else {
        eprintln!("no fonts found, skipping");
        return;
    };
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let block = &extracted.layout.blocks[0];
    let translations =
        BTreeMap::from([(block.id.clone(), "Doug Toreen, Renville İlçesi".to_string())]);
    let mut writer = BookWriter::new(&doc, &fonts);
    let report = writer
        .translate_page(&pages[0], &extracted, &translations, &lang)
        .unwrap();
    assert_eq!(report.replaced.len(), 1, "{:?}", report.kept);
    let back = celsus_pdf::Document::load(writer.finish().unwrap()).unwrap();
    let back_pages = back.pages().unwrap();
    let read = celsus_pdf::interp::interpret(&back, &back_pages[0]).unwrap();
    let lines: Vec<String> = read
        .runs
        .iter()
        .map(|r| r.glyphs.iter().map(|g| g.text.as_str()).collect::<String>())
        .filter(|t| !t.trim().is_empty())
        .collect();
    assert!(
        lines.iter().all(|t| !t.contains("County")),
        "a copy of the original is still drawn: {lines:?}"
    );
}

#[test]
fn the_wider_space_after_a_full_stop_does_not_split_a_paragraph() {
    // A justified paragraph set as TeX does, its words placed apart with no space characters, the spaces
    // stretched and wider after each full stop. It is set four times on the page, so that the stops of the
    // copies line up as the gap between two columns would.
    let line = |text: &str| {
        let words: Vec<String> = text
            .split(' ')
            .map(|w| {
                let gap = if w.ends_with('.') { 700 } else { 400 };
                format!("({w}) -{gap}")
            })
            .collect();
        format!("[{}] TJ T*", words.join(" "))
    };
    let paragraph = |top: f32| {
        format!(
            "BT /F2 10 Tf 72 {top} Td 12 TL\n{}\n{}\n{}\n{}\nET",
            line("Hello here is some text without a meaning. This text should show what a"),
            line("printed text will look like at this place. If you read this text you will get"),
            line("no information at all and the length of the words should match the"),
            line("language it is written in, as it would in a real book"),
        )
    };
    let page: Vec<String> = [700.0, 600.0, 500.0, 400.0].map(paragraph).into();
    let found = blocks(&page.join("\n"));
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(
        found
            .iter()
            .all(|b| b.starts_with("Hello") && b.contains("meaning. This")),
        "{found:?}"
    );
}

/// One glyph of Helvetica that says it reads `text`, at `x`.
fn reads_as(text: &str, x: f32) -> String {
    let utf16: String = std::iter::once(0xFEFFu16)
        .chain(text.encode_utf16())
        .map(|u| format!("{u:04X}"))
        .collect();
    format!("BT /F1 12 Tf {x} 700 Td /Span << /ActualText <{utf16}> >> BDC (a) Tj EMC ET\n")
}

#[test]
fn a_cluster_reads_as_its_actual_text_not_as_its_glyphs() {
    // A vowel drawn before the consonant it follows, as Devanagari is shaped: the glyphs come in the order
    // they are drawn, the text in the order it is read.
    let content =
        "BT /F1 12 Tf 72 700 Td /Span << /ActualText (ki) >> BDC (i) Tj (k) Tj EMC (nd) Tj ET";
    assert_eq!(blocks(content), vec!["kind".to_string()]);
}

/// The dot of a derivative is set over its letter from another font. It lies on the letter and is part of
/// the line: the letters under such marks are not a second text printed over the first.
#[test]
fn an_accent_set_over_a_letter_from_another_font_is_part_of_its_line() {
    let content = "BT /F1 12 Tf 72 700 Td (The speed q) Tj ET\n\
                   BT /F2 12 Tf 133.4 700 Td (\\250) Tj ET\n\
                   BT /F1 12 Tf 142.05 700 Td (is as q) Tj ET\n\
                   BT /F2 12 Tf 171.4 700 Td (\\250) Tj ET\n\
                   BT /F1 12 Tf 180.07 700 Td (says.) Tj ET\n";
    let found = blocks(content);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("The speed q"), "{found:?}");
    assert!(found[0].ends_with("says."), "{found:?}");
}

/// The vowel signs of Devanagari are letters by name and marks by place. Set on their consonants from a second
/// font, as some programs write them, they are part of the line like any accent.
#[test]
fn a_vowel_sign_set_on_its_letter_from_another_font_is_part_of_its_line() {
    // `/F5` writes the sign for "e" (U+0947) for `A` and the one for "i" (U+093F) for `B`.
    let signs = CHINESE
        .replace("<8336>", "<0947>")
        .replace("<6C34>", "<093F>");
    let mut content = String::new();
    for (k, x) in [72.0, 122.0, 172.0, 222.0, 272.0].into_iter().enumerate() {
        content += &format!(
            "BT /F1 12 Tf {x} 700 Td (word{k} m) Tj ET\nBT /F5 12 Tf {} 700 Td ({}) Tj ET\n",
            x + 38.0,
            if k % 2 == 0 { "A" } else { "B" }
        );
    }
    let pdf = String::from_utf8(page(&content)).unwrap().replace(
        &format!("<< /Length {} >>\nstream\n{CHINESE}", CHINESE.len()),
        &format!("<< /Length {} >>\nstream\n{signs}", signs.len()),
    );
    let pdf = pdf.as_bytes()[..pdf.find("xref\n").unwrap()].to_vec();
    let doc = celsus_pdf::Document::load(pdf).unwrap();
    let pages = doc.pages().unwrap();
    let found: Vec<String> = extract_page(&doc, &pages[0], 1)
        .unwrap()
        .layout
        .blocks
        .iter()
        .map(|b| b.plain())
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("word0"), "{found:?}");
    assert!(found[0].contains("word4"), "{found:?}");
}

/// A vowel sign is set under its consonant, a little lower than the line. The word after it is as far from
/// the consonant as any word of a justified line: the line goes on, and is not cut there as the cells of a
/// table are, which stand apart on baselines of their own.
#[test]
fn a_sign_under_a_letter_does_not_end_its_line() {
    let signs = CHINESE
        .replace("<8336>", "<0947>")
        .replace("<6C34>", "<093F>");
    let content = "BT /F5 12 Tf 72 700 Td (The line goes on m) Tj ET\n\
                   BT /F5 12 Tf 165.05 699.2 Td (A) Tj ET\n\
                   BT /F5 12 Tf 180.55 700 Td (and on to its end) Tj ET\n";
    let pdf = String::from_utf8(page(content)).unwrap().replace(
        &format!("<< /Length {} >>\nstream\n{CHINESE}", CHINESE.len()),
        &format!("<< /Length {} >>\nstream\n{signs}", signs.len()),
    );
    let pdf = pdf.as_bytes()[..pdf.find("xref\n").unwrap()].to_vec();
    let doc = celsus_pdf::Document::load(pdf).unwrap();
    let pages = doc.pages().unwrap();
    let found: Vec<String> = extract_page(&doc, &pages[0], 1)
        .unwrap()
        .layout
        .blocks
        .iter()
        .map(|b| b.plain())
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("The line goes on m"), "{found:?}");
    assert!(found[0].ends_with("and on to its end"), "{found:?}");
}

/// A heading made bold without a bold font: the same words drawn again and again, each time a hair to the
/// side. It is read once, and as bold. Words printed twice on the same spot are only printed twice.
#[test]
fn words_drawn_again_beside_themselves_are_bold() {
    let bold = |step: &str| {
        let content = format!(
            "BT /F1 10.5 Tf 72 700 Td (6.4.1 Classification of Errors) Tj {step} Td \
             (6.4.1 Classification of Errors) Tj ET\n\
             BT /F1 10.5 Tf 72 670 Td (An error is put right in the book where it was made.) Tj ET\n"
        );
        let doc = celsus_pdf::Document::load(page(&content)).unwrap();
        let pages = doc.pages().unwrap();
        let extracted = extract_page(&doc, &pages[0], 1).unwrap();
        let found: Vec<(String, bool)> = extracted
            .layout
            .blocks
            .iter()
            .map(|b| (b.plain(), b.style.bold))
            .collect();
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].0, "6.4.1 Classification of Errors");
        assert!(!found[1].1, "{found:?}");
        found[0].1
    };
    assert!(bold("-0.315 0"));
    assert!(!bold("0 0"));
}

/// The items of a list each begin with a bullet written at the head of the line. Set one under the other at
/// the spacing of a paragraph they are items all the same, each a text of its own.
#[test]
fn a_bullet_written_at_the_head_of_a_line_begins_an_item() {
    let list = |sign: &str| {
        let items = [
            "517,678 adults living with asthma in the state",
            "374,856 people living with a disease of the lung",
            "One county that fails the standard for ozone",
        ];
        let mut content = String::new();
        for (i, item) in items.iter().enumerate() {
            content += &format!(
                "BT /F1 12 Tf 72 {} Td ({sign} {item}) Tj ET\n",
                700 - 14 * i
            );
        }
        blocks(&content).len()
    };
    assert_eq!(list("\\267"), 3);
    assert_eq!(list("*"), 3);
    // A dash that happens to begin one line of a paragraph begins nothing.
    let content = "BT /F1 12 Tf 72 700 Td (The fare is charged for the whole of the journey between) Tj ET\n\
                   BT /F1 12 Tf 72 686 Td (- as the rules of the company have it - the first station) Tj ET\n\
                   BT /F1 12 Tf 72 672 Td (and the last one, whatever the way the train has taken.) Tj ET\n";
    assert_eq!(blocks(content).len(), 1);
}

/// A program that sets pages leaves signs of its own in what a glyph is said to read: where to indent to,
/// a tab. They are no letters, and nothing is written for them.
#[test]
fn a_sign_a_program_left_for_itself_is_no_text() {
    let content = "BT /F1 12 Tf 72 700 Td (*) Tj 8 0 Td /Span << /ActualText <FEFF0007> >> BDC ( ) Tj EMC \
                   8 0 Td (Given) Tj 34 0 Td /Span << /ActualText <FEFF0009> >> BDC ( ) Tj EMC 8 0 Td (name) Tj ET";
    assert_eq!(blocks(content), vec!["* Given name".to_string()]);
}

#[test]
fn a_line_of_hebrew_is_read_from_right_to_left_with_its_number_as_written() {
    // "שלום 2026" drawn from left to right as it shows: the number first, then the word from its last letter.
    let mut content = String::new();
    let mut x = 72.0;
    for t in ["2", "0", "2", "6"] {
        content += &reads_as(t, x);
        x += 6.7;
    }
    x += 4.0;
    for t in ["ם", "ו", "ל", "ש"] {
        content += &reads_as(t, x);
        x += 6.7;
    }
    assert_eq!(blocks(&content), vec!["שלום 2026".to_string()]);
}

#[test]
fn a_footnote_sign_goes_with_the_name_it_is_set_against() {
    // An author's name with a raised asterisk for the affiliation: the sign has no raised form in Unicode, and
    // left on a row of its own it would stay where it was drawn while the translated name grows or shrinks.
    let content = "BT /F1 12 Tf 72 700 Td (Andreas Gal) Tj ET \
                   BT /F1 7 Tf 139 705 Td (*) Tj ET \
                   BT /F1 12 Tf 146 700 Td (and Brendan Eich) Tj ET";
    let text = blocks(content).join(" ");
    assert!(text.contains("Gal*"), "{text}");
}

/// Three lines of a list, each as long as the others, with `mark` drawn before each.
fn list(mark: impl Fn(usize, f32) -> String) -> Vec<String> {
    let lines = [
        "Calculate the distance of each trip",
        "Eliminate the stops and the idling",
        "Set the cruising speed to forty mph",
    ];
    let mut content = String::new();
    for (i, line) in lines.iter().enumerate() {
        let y = 700.0 - 14.0 * i as f32;
        content += &mark(i, y);
        content += &format!("BT /F1 12 Tf 90 {y} Td ({line}) Tj ET\n");
    }
    blocks(&content)
}

#[test]
fn a_spot_drawn_before_a_line_begins_an_item_of_a_list() {
    // Without the spots the three lines are a paragraph; with them, three items.
    assert_eq!(list(|_, _| String::new()).len(), 1);
    let items = list(|_, y| format!("80 {} 3 3 re f\n", y + 2.0));
    assert_eq!(items.len(), 3, "{items:?}");
}

#[test]
fn numbers_that_count_up_begin_the_items_of_a_list() {
    let lines = [
        "1. Calculate the distance of each trip",
        "2. Eliminate the stops and the idling",
        "3. Set the cruising speed to forty mph",
    ];
    let content: String = lines
        .iter()
        .enumerate()
        .map(|(i, l)| format!("BT /F1 12 Tf 90 {} Td ({l}) Tj ET\n", 700 - 14 * i))
        .collect();
    assert_eq!(blocks(&content).len(), 3);
}

/// One glyph of Helvetica that says it reads `text`, at `x` on the line at `y`.
fn reads_at(text: &str, x: f32, y: f32) -> String {
    reads_as(text, x).replace(" 700 Td", &format!(" {y} Td"))
}

#[test]
fn the_short_last_line_of_a_hebrew_paragraph_ends_on_the_left() {
    // Two full lines and a last line that begins at the right edge with them and stops short: read from the
    // left it would be a line set far in, the start of something else.
    let mut content = String::new();
    for (row, letters) in [20, 20, 8].into_iter().enumerate() {
        for k in 0..letters {
            let x = 72.0 + 6.7 * (20 - letters + k) as f32;
            content += &reads_at("ש", x, 700.0 - 14.0 * row as f32);
        }
    }
    let doc = celsus_pdf::Document::load(page(&content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let blocks = &extracted.layout.blocks;
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].lines.len(), 3);
    // And the block stands where it was drawn.
    assert!(
        (blocks[0].rect.x0 - 72.0).abs() < 1.0,
        "{:?}",
        blocks[0].rect
    );
}

#[test]
fn an_arabic_letter_drawn_after_its_mark_stands_on_its_line() {
    // Browsers draw the mark first, raised, and give the pair's text to it; the letter follows without any.
    let mut content = String::new();
    for k in 0..4 {
        content += &reads_as("ب", 72.0 + 6.7 * k as f32);
    }
    content += "BT /F1 12 Tf 1 0 0 1 98.8 700 Tm /Span << /ActualText <FEFF064A0651> >> BDC \
                0 8 Td (a) Tj 0 -8 Td (a) Tj EMC ET\n";
    for k in 5..9 {
        content += &reads_as("ب", 72.0 + 6.7 * k as f32);
    }
    let text = blocks(&content);
    assert_eq!(text.len(), 1, "{text:?}");
}

#[test]
fn upright_letters_leaned_over_by_the_text_matrix_are_italics() {
    let style = |content: &str| {
        let doc = celsus_pdf::Document::load(page(content)).unwrap();
        let pages = doc.pages().unwrap();
        let extracted = extract_page(&doc, &pages[0], 1).unwrap();
        extracted.layout.blocks[0].style.italic
    };
    assert!(style(
        "BT /F1 12 Tf 1 0 0.2126 1 72 700 Tm (Leaning words) Tj ET"
    ));
    assert!(!style(
        "BT /F1 12 Tf 1 0 0 1 72 700 Tm (Upright words) Tj ET"
    ));
}

#[test]
fn text_of_a_font_that_draws_another_script_is_left_as_it_is() {
    // A page of a Hindi schoolbook set in a font from before Unicode: the letters of Devanagari under the
    // codes of Latin ones, and nothing in the font to say so. What is read off it is no text to translate.
    let content = "BT /F1 11 Tf 72 720 Td (ekuo Hkwxksy osQ ewy fl¼kar dh ;g iqLrd ^HkkSfrd Hkwxksy osQ ewy fl¼kar* osQ lkFk) Tj ET\n\
                   BT /F1 11 Tf 72 706 Td (i<+h tkuh pkfg,A bl iqLrd esa ekuo vkSj mlosQ i;kZoj.k osQ chp osQ laca/ksa dks) Tj ET\n\
                   BT /F1 11 Tf 72 692 Td (le>us dk iz;kl fd;k x;k gSA izR;sd vè;k; osQ var esa vH;kl fn, x, gSa ftuls) Tj ET\n\
                   BT /F1 11 Tf 72 678 Td (fo|kFkhZ viuh le> dks ij[k ldrs gSa vkSj u, iz'uksa ij fopkj dj ldrs gSaA) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    assert!(
        extracted.layout.blocks.iter().all(|b| b.protected),
        "{:?}",
        blocks(content)
    );
    // The same lines in words are a paragraph to translate.
    let content = "BT /F1 11 Tf 72 720 Td (This book on the principles of human geography is to be read together with the) Tj ET\n\
                   BT /F1 11 Tf 72 706 Td (book on physical geography. It tries to explain how people and the places they) Tj ET\n\
                   BT /F1 11 Tf 72 692 Td (live in belong together, and at the end of each chapter there are exercises by) Tj ET\n\
                   BT /F1 11 Tf 72 678 Td (which students can test what they have understood and think about new questions.) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    assert!(extracted.layout.blocks.iter().all(|b| !b.protected));
    // And so is a page of lines set without a space character, the words moved apart instead, as TeX sets
    // them: names with capitals do not make a line one long word that could be none.
    let line = |y: u32, words: &str| {
        let words: Vec<String> = words.split(' ').map(|w| format!("({w})")).collect();
        format!("BT /F2 11 Tf 72 {y} Td [{}] TJ ET\n", words.join(" -300 "))
    };
    let content: String = [
        "Open questions are answered by Vladimir Karpukhin and Barlas Oguz of Facebook",
        "with Sewon Min of the University of Washington and Danqi Chen of Princeton in a",
        "paper on Dense Passage Retrieval which the Association for Computational",
        "Linguistics printed in November of the year after the first Workshop in Hong",
        "Kong and before the one that was held by the same people in Punta Cana.",
    ]
    .iter()
    .cycle()
    .zip((0..25).map(|i| 720 - 14 * i))
    .map(|(words, y)| line(y, words))
    .collect();
    let doc = celsus_pdf::Document::load(page(&content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    assert!(
        extracted.layout.blocks.iter().all(|b| !b.protected),
        "{:?}",
        blocks(&content)
    );
    // A page that names the parts of a program has capitals inside its words, and that is all: the heading
    // over them is a heading to translate.
    let names = [
        "fillStyle strokeStyle shadowColor shadowBlur shadowOffsetX shadowOffsetY lineCap",
        "createLinearGradient createRadialGradient createPattern addColorStop lineJoin",
        "lineWidth miterLimit getLineDash setLineDash lineDashOffset globalAlpha textAlign",
        "textBaseline fillText strokeText measureText drawImage createImageData getImageData",
        "putImageData clearRect fillRect strokeRect beginPath closePath moveTo lineTo",
        "bezierCurveTo quadraticCurveTo arcTo isPointInPath isPointInStroke drawFocusIfNeeded",
    ];
    let mut content =
        "BT /F1 14 Tf 72 740 Td (Colors, styles and shadows of the page) Tj ET\n".to_string();
    for (i, line) in names.iter().enumerate() {
        content += &format!("BT /F1 10 Tf 72 {} Td ({line}) Tj ET\n", 710 - 14 * i);
    }
    let doc = celsus_pdf::Document::load(page(&content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    assert!(
        !extracted.layout.blocks[0].protected,
        "{:?}",
        blocks(&content)
    );
}

#[test]
fn a_word_of_one_chinese_character_is_translated() {
    // The cells of a table on a slide: what there is to drink.
    let content = "BT /F5 24 Tf 94 600 Td (A) Tj ET\n\
                   BT /F5 24 Tf 250 600 Td (B) Tj ET\n";
    let doc = celsus_pdf::Document::load(page(content)).unwrap();
    let pages = doc.pages().unwrap();
    let extracted = extract_page(&doc, &pages[0], 1).unwrap();
    let found = &extracted.layout.blocks;
    assert_eq!(found.len(), 2, "{:?}", blocks(content));
    assert_eq!(found[0].source(), "茶");
    assert!(found.iter().all(|b| !b.protected));
}
