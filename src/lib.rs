#![forbid(unsafe_code)]
// A Party's bytes are read here: every offset, length and index is checked
// and refused when it does not fit, never wrapped or a panic; the tests'
// own made-up bytes are left to them.
#![cfg_attr(
    not(test),
    warn(clippy::arithmetic_side_effects, clippy::indexing_slicing)
)]

//! The CSV content contract — a technology of `xmip-core-contract`.
//!
//! ADR-0010: a contract is the content axis, not a transport. This implements the
//! capability's [`Contract`] trait for CSV: every non-empty record must have the
//! same number of fields as the first. The records are the Foundation's walk,
//! `message::record`, which the CSV shape sections by too: RFC 4180 quoting,
//! `""` for a quote, and a quoted field may carry a line break.
//!
//! This walked lines on its own until 2026-09-23, and refused a quoted line
//! break the shape accepted, and took a quote anywhere in a field as opening
//! one (open-problems.md, problem 25, row d).
//!
//! **Validated a record at a time, never whole** (open problem 50, the
//! owner, 2026-12-02: *Yes, go ahead*): the Stream is read through the
//! walk streamed (`message::record`'s `read_records`), a piece and the
//! record that straddles it held at a time, so it holds in bounded memory
//! whatever its length. Bytes that are not text are an error where the walk
//! meets them; until 2026-12-02 the Stream was read whole and held so.
//! The first records of another field count are each an issue, up to
//! [`MOST`]; the rest are counted, and one last issue says how many.
//!
//! **Built with its `declaration` feature alone** the crate is
//! [`declaration`].

#[cfg(feature = "declaration")]
pub mod declaration;

#[cfg(feature = "default")]
use contract::{
    Contract, ContractDescriptor, ContractError, ContractFactory, ContractId, ValidationIssue,
    ValidationResult, unread,
};
#[cfg(feature = "default")]
use message::record::{self, Delimited, Record, Walked};
#[cfg(feature = "default")]
use stream::BaseStream;
#[cfg(feature = "default")]
use xcore::settings::Settings;

/// The bytes the walk reads a Stream in: a piece, and the record that
/// straddles it, are what validating it holds.
#[cfg(feature = "default")]
const PIECE: usize = 64 * 1024;

/// The most records of another field count named one by one: how many a
/// file holds is its sender's to choose.
#[cfg(feature = "default")]
const MOST: usize = 100;

/// The CSV contract.
#[cfg(feature = "default")]
#[derive(Debug)]
pub struct Csv {
    descriptor: ContractDescriptor,
}

#[cfg(feature = "default")]
impl Csv {
    #[must_use]
    pub fn new() -> Self {
        Self {
            descriptor: ContractDescriptor {
                id: ContractId("csv".to_string()),
                version: "1".to_string(),
                representation: codec::mime::CSV.to_string(),
            },
        }
    }
}

#[cfg(feature = "default")]
impl Default for Csv {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "default")]
impl Contract for Csv {
    fn descriptor(&self) -> &ContractDescriptor {
        &self.descriptor
    }

    fn identify(&self, stream: &BaseStream) -> Result<bool, ContractError> {
        text(stream)?;
        // The header is the first line, read where it lies; no line after
        // it is cut.
        Ok(stream
            .load()?
            .split(|byte| *byte == b'\n')
            .next()
            .is_some_and(|header| header.contains(&b',')))
    }

    fn validate(&self, stream: &BaseStream) -> Result<ValidationResult, ContractError> {
        let mut reader = stream.reader().map_err(unread)?;
        let mut walk = Walk::default();
        let walked = Delimited::default()
            .read_records(&mut reader, PIECE, |bytes, found| walk.take(bytes, found));
        walk.say_the_rest();
        match walked {
            Ok(()) => {}
            Err(Walked::Refused(error)) => return Err(error),
            Err(Walked::Read(failed)) => return Err(unread(failed)),
            // The walk cannot say where the next record starts once one
            // cannot be cut, so the first malformed record is the last one
            // read; the line it stopped on is read again from the start.
            Err(Walked::Stopped(reason, at)) => {
                let line = line_of(stream, at)?;
                walk.issues
                    .push(ValidationIssue::at("malformed", reason, line));
            }
        }
        Ok(ValidationResult::of(walk.issues))
    }
}

/// What the walk has found so far: where the next record begins, in bytes
/// and in the line breaks before it, the field count the first record set,
/// the issues, and how many records of another count are past the most
/// named.
#[cfg(feature = "default")]
#[derive(Default)]
struct Walk {
    at: u64,
    lines: usize,
    expected: Option<usize>,
    issues: Vec<ValidationIssue>,
    unnamed: usize,
}

#[cfg(feature = "default")]
impl Walk {
    /// `found`, whose ranges index `bytes`, its text checked and its fields
    /// held to the first record's count; a record that carries a line break
    /// is placed by the line it opens on.
    fn take(&mut self, bytes: &[u8], found: &Record) -> Result<(), ContractError> {
        let (Some(written), Some(after)) =
            (bytes.get(found.range.clone()), bytes.get(found.range.end..))
        else {
            return Err(ContractError::new(
                "the walk placed a record outside the piece it read",
            ));
        };
        if let Err((reason, at)) = record::text(written) {
            return Err(not_text(reason, past(self.at, at)?));
        }
        let line = self.lines.checked_add(1).ok_or_else(too_long)?;
        let ended = ending(after);
        self.at = past(past(self.at, written.len())?, ended)?;
        self.lines = self
            .lines
            .checked_add(codec::place::line_breaks(written))
            .and_then(|lines| lines.checked_add(usize::from(ended > 0)))
            .ok_or_else(too_long)?;
        if written.is_empty() {
            return Ok(());
        }
        let count = found.fields.len();
        match self.expected {
            None => self.expected = Some(count),
            Some(want) if count != want && self.issues.len() >= MOST => {
                self.unnamed = self.unnamed.saturating_add(1);
            }
            Some(want) if count != want => self.issues.push(ValidationIssue::at(
                "field-count",
                format!("row has {count} fields, the header has {want}"),
                format!("line {line}"),
            )),
            Some(_) => {}
        }
        Ok(())
    }

    /// One issue for the records of another field count past the most
    /// named, where there are any.
    fn say_the_rest(&mut self) {
        if self.unnamed > 0 {
            let message = format!(
                "{} more rows have another number of fields than the header; the first {MOST} \
                 are named",
                self.unnamed
            );
            self.issues
                .push(ValidationIssue::new("field-count", message, None));
        }
    }
}

/// The bytes of the line break that ends a record, `after` it: two for CR
/// LF, one for LF, none where the Stream ends.
#[cfg(feature = "default")]
fn ending(after: &[u8]) -> usize {
    if after.starts_with(b"\r\n") {
        2
    } else {
        usize::from(after.first() == Some(&b'\n'))
    }
}

/// Loads the contract a Location names: CSV binds to nothing, so only an
/// empty reference loads it, and anything else is refused rather than
/// ignored.
#[cfg(feature = "default")]
#[derive(Debug)]
pub struct CsvFactory;

#[cfg(feature = "default")]
impl ContractFactory for CsvFactory {
    fn technology(&self) -> &'static str {
        declaration::NAME
    }

    fn settings(&self) -> &'static Settings {
        declaration::SETTINGS
    }

    fn load(&self, reference: &str) -> Result<Box<dyn Contract>, ContractError> {
        if reference.trim().is_empty() {
            return Ok(Box::new(Csv::new()));
        }
        Err(ContractError {
            message: format!("csv takes no reference, got {reference:?}"),
        })
    }
}

/// CSV is text; bytes that are not are an error, not an issue.
#[cfg(feature = "default")]
fn text(stream: &BaseStream) -> Result<(), ContractError> {
    match record::text(stream.load()?) {
        Ok(()) => Ok(()),
        Err((reason, at)) => Err(not_text(reason, past(0, at)?)),
    }
}

/// Bytes that are not text, at byte `at` of the Stream, for `reason`.
#[cfg(feature = "default")]
fn not_text(reason: &str, at: u64) -> ContractError {
    ContractError::new(format!("not text: {reason} at byte {at}"))
}

/// The byte `by` bytes past byte `at`: refused where it does not fit a
/// count of the Stream's bytes, never wrapped.
#[cfg(feature = "default")]
fn past(at: u64, by: usize) -> Result<u64, ContractError> {
    u64::try_from(by)
        .ok()
        .and_then(|by| at.checked_add(by))
        .ok_or_else(too_long)
}

/// A Stream longer than this machine counts its bytes or lines in.
#[cfg(feature = "default")]
fn too_long() -> ContractError {
    ContractError::new("the Stream is longer than its bytes and lines are counted in")
}

/// Where byte `at` of the Stream is, as the line it is on, read again from
/// the Stream's start a piece at a time (`codec::place`).
#[cfg(feature = "default")]
fn line_of(stream: &BaseStream, at: u64) -> Result<String, ContractError> {
    let again = stream.reader().map_err(unread)?;
    let Ok(at) = usize::try_from(at) else {
        return Err(too_long());
    };
    let (line, _) = codec::place::line_and_column_read(again, at).map_err(unread)?;
    Ok(format!("line {line}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use contract::fixture::stream_as;
    use stream::XmipStream;

    fn stream(text: &str) -> XmipStream {
        stream_as(text, Some(codec::mime::CSV))
    }

    #[test]
    fn consistent_rows_are_valid() {
        let held = Csv::new()
            .validate(&stream("a,b,c\n1,2,3\n4,5,6"))
            .expect("a Stream in memory should be judged");
        assert!(held.valid, "issues: {:?}", held.issues);
    }

    #[test]
    fn a_short_row_is_an_issue() {
        let held = Csv::new()
            .validate(&stream("a,b,c\n1,2"))
            .expect("a Stream in memory should be judged");
        assert!(!held.valid);
        assert_eq!(held.issues[0].code, "field-count");
    }

    #[test]
    fn a_file_of_short_rows_names_the_most_and_counts_the_rest() {
        let judged = |rows: usize| {
            let text = format!("a,b\n{}", "1\n".repeat(rows));
            let held = Csv::new().validate(&stream(&text));
            held.expect("a Stream in memory should be judged").issues
        };
        assert_eq!(judged(MOST).len(), MOST);
        let issues = judged(20_000);
        assert_eq!(issues.len(), MOST + 1);
        assert_eq!(issues[MOST - 1].path.as_deref(), Some("line 101"));
        assert_eq!(issues[MOST].code, "field-count");
        assert_eq!(
            issues[MOST].message,
            "19900 more rows have another number of fields than the header; the first 100 \
             are named"
        );
    }

    #[test]
    fn quoted_commas_do_not_count_as_fields() {
        let held = Csv::new()
            .validate(&stream("a,b\n\"x,y\",z"))
            .expect("a Stream in memory should be judged");
        assert!(held.valid, "issues: {:?}", held.issues);
    }

    #[test]
    fn an_unclosed_quote_is_malformed() {
        let held = Csv::new()
            .validate(&stream("a,b\n\"oops,z"))
            .expect("a Stream in memory should be judged");
        assert_eq!(held.issues[0].code, "malformed");
    }

    #[test]
    fn records_across_pieces_are_walked_whole_and_placed_by_the_lines_they_open_on() {
        // Far more than a piece: a record with a quoted line break every
        // seven thousand, one short row deep inside, and at the end one
        // that cannot be cut, placed by reading the Stream again.
        let mut text = String::from("a,b,c\n");
        for row in 0..20_000 {
            text.push_str(match row {
                15_000 => "1,2\n",
                _ if row % 7_000 == 0 => "\"two\nlines\",2,3\n",
                _ => "1,2,3\n",
            });
        }
        text.push_str("\"a\"b,c\n");
        assert!(text.len() > PIECE, "a piece's edge crossed");
        let held = Csv::new()
            .validate(&stream(&text))
            .expect("a Stream in memory should be judged");
        let placed: Vec<(&str, &str)> = held
            .issues
            .iter()
            .map(|issue| (issue.code.as_ref(), issue.path.as_deref().unwrap_or("")))
            .collect();
        assert_eq!(
            placed,
            [("field-count", "line 15005"), ("malformed", "line 20005")]
        );
    }

    #[test]
    fn bytes_that_are_not_text_are_an_error_at_their_byte_in_the_stream() {
        let bytes = b"a,b\n1,2\n3,\x00\n".to_vec();
        let nul = XmipStream::new(xcore::XmipStreamId::new(1), bytes, None);
        let refused = Csv::new()
            .validate(&nul)
            .expect_err("bytes that are not text should be refused");
        assert_eq!(refused.message, "not text: a NUL byte at byte 10");
    }

    #[test]
    fn a_comma_header_identifies_as_csv() {
        assert!(
            Csv::new()
                .identify(&stream("a,b,c"))
                .expect("a Stream in memory should be looked at")
        );
    }

    #[test]
    fn a_quoted_line_break_is_one_field_and_rows_are_placed_by_their_first_line() {
        // Row d of problem 25: this contract refused a quoted line break the
        // CSV shape accepted. One walk now, and the record after a two-line
        // record is found on the line it really starts on.
        let held = Csv::new()
            .validate(&stream("a,b\n\"two\nlines\",z\n1"))
            .expect("a Stream in memory should be judged");
        assert_eq!(held.issues.len(), 1, "issues: {:?}", held.issues);
        assert_eq!(held.issues[0].code, "field-count");
        assert_eq!(held.issues[0].path.as_deref(), Some("line 4"));
    }

    #[test]
    fn a_quote_inside_a_field_is_content_and_after_a_closing_one_is_not() {
        // RFC 4180: a quote opens a field only where the field starts. This
        // contract took one anywhere as opening, and called `x"y` unclosed.
        let held = Csv::new()
            .validate(&stream("a,b\nx\"y,z"))
            .expect("a Stream in memory should be judged");
        assert!(held.valid, "issues: {:?}", held.issues);

        let held = Csv::new()
            .validate(&stream("a,b\n\"x\"y,z"))
            .expect("a Stream in memory should be judged");
        assert_eq!(held.issues[0].code, "malformed");
    }

    #[test]
    fn csv_declares_its_settings_and_reads_through_them() {
        use declaration::SETTINGS;
        use xcore::settings::{Applies, given};
        SETTINGS.assert_sound();
        let bare = CsvFactory
            .open(Applies::Both, &[])
            .expect("no setting should load the bare contract");
        assert_eq!(bare.descriptor().id.0, "csv");
        assert!(
            CsvFactory.load("orders").is_err(),
            "a reference csv cannot read"
        );
        let refused = CsvFactory
            .open(Applies::Receive, &[given("reference", "orders")])
            .err()
            .expect("an undeclared setting should be refused");
        assert!(refused.message.contains("reference"), "{}", refused.message);
    }
}
