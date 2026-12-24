//! How apps see the printer that leads to the person's own computer.

use super::ipp::{
    Answer, BOOLEAN, ENUM, FORMAT, INTEGER, KEYWORD, NAME, PRINTER, RANGE, TEXT, URI,
};
use std::fmt::Write;

pub const PRINTER_NAME: &str = "Your-printer";
const TITLE: &str = "Your printer";

/// What our printer understands. The numbers are in RFC 8011 and in the documentation of CUPS.
pub mod operation {
    pub const PRINT_JOB: u16 = 0x02;
    pub const VALIDATE_JOB: u16 = 0x04;
    pub const CREATE_JOB: u16 = 0x05;
    pub const SEND_DOCUMENT: u16 = 0x06;
    pub const CANCEL_JOB: u16 = 0x08;
    pub const GET_JOB: u16 = 0x09;
    pub const GET_JOBS: u16 = 0x0a;
    pub const GET_PRINTER: u16 = 0x0b;
    pub const GET_DEFAULT: u16 = 0x4001;
    pub const GET_PRINTERS: u16 = 0x4002;

    pub const ALL: [u16; 10] = [
        PRINT_JOB,
        VALIDATE_JOB,
        CREATE_JOB,
        SEND_DOCUMENT,
        CANCEL_JOB,
        GET_JOB,
        GET_JOBS,
        GET_PRINTER,
        GET_DEFAULT,
        GET_PRINTERS,
    ];
}

/// The name in PostScript, the name in IPP, and the size in points.
const PAPERS: [(&str, &str, [u16; 2]); 8] = [
    ("A4", "iso_a4_210x297mm", [595, 842]),
    ("Letter", "na_letter_8.5x11in", [612, 792]),
    ("Legal", "na_legal_8.5x14in", [612, 1008]),
    ("A3", "iso_a3_297x420mm", [842, 1191]),
    ("Tabloid", "na_ledger_11x17in", [792, 1224]),
    ("A5", "iso_a5_148x210mm", [420, 595]),
    ("ISOB5", "iso_b5_176x250mm", [499, 709]),
    ("Executive", "na_executive_7.25x10.5in", [522, 756]),
];

/// Where people use Letter and not A4, as glibc has it.
const LETTER: [&str; 12] = [
    "US", "CA", "MX", "PH", "CL", "CO", "CR", "GT", "NI", "PA", "SV", "VE",
];

/// The paper that people have where the desktop's language is from.
fn usual_paper() -> &'static (&'static str, &'static str, [u16; 2]) {
    let names = ["LC_ALL", "LC_PAPER", "LANG"];
    let set = names.iter().filter_map(|name| std::env::var(name).ok());
    let place = set.into_iter().find(|locale| !locale.is_empty());
    let place = place.unwrap_or_default();
    let place = place.split_once('_').map(|(_, place)| place);
    let is_letter = place.is_some_and(|place| LETTER.iter().any(|one| place.starts_with(one)));
    &PAPERS[usize::from(is_letter)]
}

pub fn address() -> String {
    format!("ipp://localhost/printers/{PRINTER_NAME}")
}

/// Adds the printer to an answer.
pub fn describe(answer: Answer, seconds: i32) -> Answer {
    let numbers = |numbers: &[u16]| {
        let numbers = numbers.iter();
        numbers
            .map(|number| i32::from(*number).to_be_bytes())
            .collect::<Vec<_>>()
    };
    let once: Vec<u8> = [1_i32, 1].iter().flat_map(|n| n.to_be_bytes()).collect();
    answer
        .group(PRINTER)
        .add(NAME, "printer-name", PRINTER_NAME)
        .add(TEXT, "printer-info", TITLE)
        .add(TEXT, "printer-location", "")
        .add(TEXT, "printer-make-and-model", "Fae")
        .add(URI, "printer-uri-supported", address())
        .add(KEYWORD, "uri-security-supported", "none")
        .add(KEYWORD, "uri-authentication-supported", "none")
        // In color, and in black and white.
        .number(ENUM, "printer-type", 0x0c)
        // Has nothing to do.
        .number(ENUM, "printer-state", 3)
        .add(KEYWORD, "printer-state-reasons", "none")
        .add(TEXT, "printer-state-message", "")
        .number(INTEGER, "printer-state-change-time", 0)
        .number(INTEGER, "printer-up-time", seconds.max(1))
        .number(INTEGER, "queued-job-count", 0)
        .yes("printer-is-accepting-jobs", true)
        .yes("printer-is-shared", false)
        .yes("printer-is-temporary", false)
        .yes("color-supported", true)
        .add_all(BOOLEAN, "multiple-document-jobs-supported", [[0]])
        .add_all(KEYWORD, "ipp-versions-supported", ["1.1", "2.0"])
        .add_all(ENUM, "operations-supported", numbers(&operation::ALL))
        .add(0x47, "charset-configured", "utf-8")
        .add(0x47, "charset-supported", "utf-8")
        .add(0x48, "natural-language-configured", "en")
        .add(0x48, "generated-natural-language-supported", "en")
        .add(FORMAT, "document-format-default", "application/pdf")
        .add(FORMAT, "document-format-supported", "application/pdf")
        .add(KEYWORD, "compression-supported", "none")
        .add(KEYWORD, "pdl-override-supported", "not-attempted")
        .add_all(
            KEYWORD,
            "job-creation-attributes-supported",
            ["copies", "media", "sides"],
        )
        .number(INTEGER, "copies-default", 1)
        .add(RANGE, "copies-supported", once)
        .add(KEYWORD, "sides-default", "one-sided")
        .add(KEYWORD, "sides-supported", "one-sided")
        .add(KEYWORD, "media-default", usual_paper().1)
        .add(KEYWORD, "media-ready", usual_paper().1)
        .add_all(KEYWORD, "media-supported", PAPERS.map(|(_, name, _)| name))
}

/// The same in a PPD file, which many apps still read.
pub fn ppd() -> String {
    let usual = usual_paper().0;
    let mut text = String::from(
        "*PPD-Adobe: \"4.3\"\n\
         *FormatVersion: \"4.3\"\n\
         *FileVersion: \"1.0\"\n\
         *LanguageVersion: English\n\
         *LanguageEncoding: ISOLatin1\n\
         *PCFileName: \"FAE.PPD\"\n\
         *Manufacturer: \"Fae\"\n\
         *Product: \"(Fae)\"\n\
         *ModelName: \"Fae\"\n\
         *ShortNickName: \"Fae\"\n\
         *NickName: \"Fae\"\n\
         *PSVersion: \"(3010.000) 0\"\n\
         *LanguageLevel: \"3\"\n\
         *ColorDevice: True\n\
         *DefaultColorSpace: RGB\n\
         *FileSystem: False\n\
         *Throughput: \"100\"\n\
         *LandscapeOrientation: Plus90\n\
         *TTRasterizer: Type42\n\
         *cupsVersion: 2.2\n\
         *cupsFilter2: \"application/pdf application/pdf 0 -\"\n",
    );
    for option in ["PageSize", "PageRegion"] {
        text += &format!(
            "*OpenUI *{option}/Paper: PickOne\n\
             *OrderDependency: 10 AnySetup *{option}\n\
             *Default{option}: {usual}\n"
        );
        for (name, _, [width, height]) in PAPERS {
            let _ = writeln!(
                text,
                "*{option} {name}: \"<</PageSize[{width} {height}]>>setpagedevice\""
            );
        }
        let _ = writeln!(text, "*CloseUI: *{option}");
    }
    // The person's own printer decides about margins.
    let _ = writeln!(text, "*DefaultImageableArea: {usual}");
    for (name, _, [width, height]) in PAPERS {
        let _ = writeln!(text, "*ImageableArea {name}: \"0 0 {width} {height}\"");
    }
    let _ = writeln!(text, "*DefaultPaperDimension: {usual}");
    for (name, _, [width, height]) in PAPERS {
        let _ = writeln!(text, "*PaperDimension {name}: \"{width} {height}\"");
    }
    text + "*DefaultFont: Courier\n*Font Courier: Standard \"(1.05)\" Standard ROM\n"
}
