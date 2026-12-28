//! The text files of the content, in TOML. Reading says what is wrong with a file that
//! was written by hand. Writing over a file changes only the values that differ, so that
//! its comments and its layout stay. CPU only, no Direct3D.

use crate::{models::file::write, trees::params::Field};
use std::{fs, io, path::Path};
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, TableLike, Value};

const VERSION_KEY: &str = "version";

/// A new file of this version, to be filled.
pub fn new(version: u32) -> DocumentMut {
    let mut document = DocumentMut::new();
    document[VERSION_KEY] = integer(version);
    document
}

/// The line, from 1, of a place in a text.
fn line_of(text: &str, at: usize) -> usize {
    1 + text.bytes().take(at).filter(|&byte| byte == b'\n').count()
}

fn document(text: &str) -> Result<DocumentMut, String> {
    text.parse::<DocumentMut>()
        .map_err(|error| match error.span() {
            Some(span) => format!("Line {}: {}", line_of(text, span.start), error.message()),
            None => error.message().to_owned(),
        })
}

/// The text of a file of `version`. A later version is refused.
pub fn parse(text: &str, version: u32) -> Result<DocumentMut, String> {
    let document = document(text)?;
    match document.get(VERSION_KEY).and_then(Item::as_integer) {
        Some(found) if found == i64::from(version) => Ok(document),
        Some(found) => Err(format!(
            "Its version is {found}, this program reads {version}."
        )),
        None => Err(format!("It does not say its `{VERSION_KEY}`.")),
    }
}

pub fn read(path: &Path, version: u32) -> Result<DocumentMut, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    parse(&text, version)
}

/// The values of a table, each asked for by its key. A value that the table lacks
/// leaves what it is read into as it is; `finish` refuses the keys that were not asked
/// for, so that a key with a mistake in its name does not go unnoticed.
pub struct Reader<'a> {
    table: &'a dyn TableLike,
    /// What the messages put before the keys.
    within: String,
    asked: Vec<String>,
}

impl<'a> Reader<'a> {
    pub fn new(document: &'a DocumentMut) -> Self {
        Self {
            table: document.as_table(),
            within: String::new(),
            asked: vec![VERSION_KEY.to_owned()],
        }
    }

    fn inner(table: &'a dyn TableLike, within: String) -> Self {
        Self {
            table,
            within,
            asked: Vec::new(),
        }
    }

    fn item(&mut self, key: &str) -> Option<&'a Item> {
        self.asked.push(key.to_owned());
        self.table.get(key)
    }

    /// Takes in a key that is no longer read, so that `finish` does not refuse it.
    pub fn skip(&mut self, key: &str) {
        self.item(key);
    }

    pub fn wrong(&self, key: &str, expected: &str) -> String {
        format!("`{}{key}` must be {expected}.", self.within)
    }

    fn take<T>(
        &mut self,
        key: &str,
        expected: &str,
        of: impl FnOnce(&'a Item) -> Option<T>,
    ) -> Result<Option<T>, String> {
        match self.item(key) {
            Some(item) => of(item).map(Some).ok_or_else(|| self.wrong(key, expected)),
            None => Ok(None),
        }
    }

    pub fn number(&mut self, key: &str, value: &mut f32) -> Result<(), String> {
        let read = self.take(key, "a number", |item| item.as_value().and_then(to_number))?;
        *value = read.unwrap_or(*value);
        Ok(())
    }

    pub fn count(&mut self, key: &str, value: &mut u32) -> Result<(), String> {
        let read = self.take(key, "a whole number", |item| {
            u32::try_from(item.as_integer()?).ok()
        })?;
        *value = read.unwrap_or(*value);
        Ok(())
    }

    pub fn flag(&mut self, key: &str, value: &mut bool) -> Result<(), String> {
        let read = self.take(key, "true or false", Item::as_bool)?;
        *value = read.unwrap_or(*value);
        Ok(())
    }

    pub fn numbers<const N: usize>(
        &mut self,
        key: &str,
        value: &mut [f32; N],
    ) -> Result<(), String> {
        let expected = format!("a list of {N} numbers");
        let read = self.take(key, &expected, |item| {
            let numbers: Option<Vec<f32>> = item.as_array()?.iter().map(to_number).collect();
            <[f32; N]>::try_from(numbers?).ok()
        })?;
        *value = read.unwrap_or(*value);
        Ok(())
    }

    /// A list of at most `most` numbers.
    pub fn number_list(&mut self, key: &str, most: usize) -> Result<Option<Vec<f32>>, String> {
        let expected = format!("a list of at most {most} numbers");
        self.take(key, &expected, |item| {
            let numbers: Option<Vec<f32>> = item.as_array()?.iter().map(to_number).collect();
            numbers.filter(|numbers| numbers.len() <= most)
        })
    }

    pub fn text(&mut self, key: &str) -> Result<Option<&'a str>, String> {
        self.take(key, "a text in quotes", Item::as_str)
    }

    /// A list of lists of numbers, each of one of the lengths of `lengths`.
    pub fn rows(
        &mut self,
        key: &str,
        lengths: std::ops::RangeInclusive<usize>,
    ) -> Result<Vec<Vec<f32>>, String> {
        let expected = format!("a list of lists of {lengths:?} numbers");
        let read = self.take(key, &expected, |item| {
            let row = |row: &Value| {
                let row: Option<Vec<f32>> = row.as_array()?.iter().map(to_number).collect();
                row.filter(|row| lengths.contains(&row.len()))
            };
            item.as_array()?.iter().map(row).collect::<Option<Vec<_>>>()
        })?;
        Ok(read.unwrap_or_default())
    }

    /// A list of whole numbers.
    pub fn counts(&mut self, key: &str) -> Result<Vec<u32>, String> {
        let read = self.take(key, "a list of whole numbers", |item| {
            let count = |value: &Value| u32::try_from(value.as_integer()?).ok();
            item.as_array()?
                .iter()
                .map(count)
                .collect::<Option<Vec<_>>>()
        })?;
        Ok(read.unwrap_or_default())
    }

    /// Every key of a table whose keys are not known beforehand, with its value.
    pub fn entries(&mut self) -> Vec<(&'a str, &'a Item)> {
        let entries: Vec<_> = self.table.iter().collect();
        self.asked
            .extend(entries.iter().map(|(key, _)| (*key).to_owned()));
        entries
    }

    /// The identity of an asset: 16 hexadecimal digits.
    pub fn identity(&mut self, key: &str) -> Result<Option<u64>, String> {
        let expected = "an identity: 16 hexadecimal digits in quotes, not all zeros";
        self.take(key, expected, |item| {
            let bits = u64::from_str_radix(item.as_str()?, 16).ok()?;
            (bits != 0).then_some(bits)
        })
    }

    /// One of the parameters that a `visit` names.
    pub fn field(&mut self, key: &str, field: Field) -> Result<(), String> {
        match field {
            Field::Number(value, ..) => self.number(key, value),
            Field::Count(value, ..) => self.count(key, value),
        }
    }

    pub fn table(&mut self, key: &str) -> Result<Option<Reader<'a>>, String> {
        let within = format!("{}{key}.", self.within);
        let table = self.take(key, "a table", Item::as_table_like)?;
        Ok(table.map(|table| Reader::inner(table, within)))
    }

    /// The tables of a list of them, written `[[key]]`.
    pub fn tables(&mut self, key: &str) -> Result<Vec<Reader<'a>>, String> {
        let within = format!("{}{key}", self.within);
        let tables = self.take(key, "a list of tables", Item::as_array_of_tables)?;
        Ok(tables
            .into_iter()
            .flat_map(ArrayOfTables::iter)
            .enumerate()
            .map(|(at, table)| Reader::inner(table, format!("{within}[{at}].")))
            .collect())
    }

    pub fn finish(self) -> Result<(), String> {
        let unknown = self
            .table
            .iter()
            .find(|(key, _)| !self.asked.iter().any(|asked| asked == key));
        match unknown {
            Some((key, _)) => Err(format!("`{}{key}` is not known.", self.within)),
            None => Ok(()),
        }
    }
}

pub fn to_number(value: &Value) -> Option<f32> {
    let number = value
        .as_float()
        .or_else(|| value.as_integer().map(|whole| whole as f64))?;
    Some(number as f32).filter(|number| number.is_finite())
}

/// The shortest number that reads back as this one: 0.1, not 0.10000000149011612.
fn shortest(number: f32) -> f64 {
    number
        .to_string()
        .parse()
        .unwrap_or_else(|_| f64::from(number))
}

pub fn number(number: f32) -> Item {
    toml_edit::value(shortest(number))
}

pub fn integer(number: u32) -> Item {
    toml_edit::value(i64::from(number))
}

pub fn flag(flag: bool) -> Item {
    toml_edit::value(flag)
}

pub fn text(text: &str) -> Item {
    toml_edit::value(text)
}

/// The identity of an asset, as `Reader::identity` reads it.
pub fn identity(bits: u64) -> Item {
    text(&format!("{bits:016x}"))
}

/// A text with a comment after it, which says to a reader what the text stands for.
pub fn explained(value: &str, comment: &str) -> Item {
    let mut value = Value::from(value);
    value.decor_mut().set_suffix(format!("  # {comment}"));
    Item::Value(value)
}

pub fn numbers(numbers: &[f32]) -> Item {
    let numbers: Array = numbers.iter().map(|&number| shortest(number)).collect();
    toml_edit::value(numbers)
}

pub fn counts(counts: &[u32]) -> Item {
    let counts: Array = counts.iter().map(|&count| i64::from(count)).collect();
    toml_edit::value(counts)
}

/// A list of lists of numbers, one a line.
pub fn rows(rows: impl Iterator<Item = Vec<f32>>) -> Item {
    let mut list: Array = rows
        .map(|row| {
            let row: Array = row.into_iter().map(shortest).collect();
            let mut row = Value::Array(row);
            row.decor_mut().set_prefix("\n    ");
            row
        })
        .collect();
    if !list.is_empty() {
        list.set_trailing("\n");
        list.set_trailing_comma(true);
    }
    toml_edit::value(list)
}

pub fn field(field: &Field) -> Item {
    match field {
        Field::Number(value, ..) => number(**value),
        Field::Count(value, ..) => integer(**value),
    }
}

/// Whether two values say the same, however each is written.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.value() == b.value(),
        (Value::Boolean(a), Value::Boolean(b)) => a.value() == b.value(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same(a, b))
        }
        _ => matches!((to_number(a), to_number(b)), (Some(a), Some(b)) if a == b),
    }
}

/// Gives `old` the values of `new`, keeping how `old` writes those that are the same,
/// and its comments.
fn merge(old: &mut Table, new: &Table) {
    let gone: Vec<String> = old
        .iter()
        .map(|(key, _)| key.to_owned())
        .filter(|key| !new.contains_key(key))
        .collect();
    for key in gone {
        old.remove(&key);
    }
    for (key, item) in new {
        match (old.get_mut(key), item) {
            (Some(Item::Value(old)), Item::Value(new)) => {
                if !same(old, new) {
                    let explains = new
                        .decor()
                        .suffix()
                        .and_then(|suffix| suffix.as_str())
                        .is_some_and(|suffix| suffix.contains('#'));
                    let decor = old.decor().clone();
                    old.clone_from(new);
                    if !explains {
                        *old.decor_mut() = decor;
                    }
                }
            }
            (Some(Item::Table(old)), Item::Table(new)) => merge(old, new),
            (Some(Item::ArrayOfTables(old)), Item::ArrayOfTables(new)) => {
                while old.len() > new.len() {
                    old.remove(old.len() - 1);
                }
                for (at, table) in new.iter().enumerate() {
                    match old.get_mut(at) {
                        Some(old) => merge(old, table),
                        None => old.push(table.clone()),
                    }
                }
            }
            _ => {
                old.insert(key, item.clone());
            }
        }
    }
}

/// The text of `new` written over `old`.
pub fn over(old: &str, new: &DocumentMut) -> Result<String, String> {
    let mut merged = document(old)?;
    merge(merged.as_table_mut(), new.as_table());
    Ok(merged.to_string())
}

/// Writes a file, over the one that is there if there is one. One that has a mistake is
/// left as it is, for what was written in it not to be lost.
pub fn save(path: &Path, new: &DocumentMut) -> io::Result<()> {
    let text = match fs::read_to_string(path) {
        Ok(old) => over(&old, new).map_err(|error| {
            let why = format!("The file has a mistake to fix first. {error}");
            io::Error::new(io::ErrorKind::InvalidData, why)
        })?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => new.to_string(),
        Err(error) => return Err(error),
    };
    write(text.as_bytes(), path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writing over a file keeps its comments and how it writes what has not changed.
    #[test]
    fn writing_over_a_file_keeps_its_comments() {
        let old = "# A rock.\nversion = 1\nroughness = 1 # wet\nmetallic = 0.0 # none\n";
        let mut new = new(1);
        new["roughness"] = number(1.0);
        new["metallic"] = number(0.1);
        assert_eq!(
            over(old, &new).unwrap(),
            "# A rock.\nversion = 1\nroughness = 1 # wet\nmetallic = 0.1 # none\n"
        );
        let broken = parse("version = 1\n\nroughness = \n", 1).unwrap_err();
        assert!(broken.starts_with("Line 3:"), "{broken}");
    }
}
