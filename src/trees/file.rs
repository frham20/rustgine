//! `.rgtree`: the parameters of a tree as `key=value` lines of text, which grow
//! the same tree again.

use super::params::{ConiferParams, Field};
use std::{collections::HashMap, fs, io, path::Path};

pub const EXTENSION: &str = "rgtree";
const VERSION: u32 = 1;

fn text(params: &ConiferParams) -> String {
    let mut out = format!("{EXTENSION}={VERSION}\n");
    let mut copy = *params;
    copy.visit(&mut |key, field| {
        out += &match field {
            Field::Number(value, ..) => format!("{key}={value}\n"),
            Field::Count(value, ..) => format!("{key}={value}\n"),
        };
    });
    out
}

/// A parameter that the file does not give, or gives as something other than a
/// number, is the one of the Pine; a number out of its range comes back to it.
fn parse(text: &str) -> Result<ConiferParams, String> {
    let lines: HashMap<&str, &str> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect();
    match lines.get(EXTENSION).map(|version| version.parse::<u32>()) {
        Some(Ok(VERSION)) => {}
        Some(Ok(version)) => {
            return Err(format!(
                "Its version is {version}, this program reads {VERSION}."
            ))
        }
        _ => return Err("It is not a Rustgine tree.".into()),
    }
    let mut params = ConiferParams::default();
    params.visit(&mut |key, field| {
        let Some(text) = lines.get(key) else { return };
        match field {
            Field::Number(value, ..) => {
                if let Some(read) = text.parse::<f32>().ok().filter(|read| read.is_finite()) {
                    *value = read;
                }
            }
            Field::Count(value, ..) => *value = text.parse().unwrap_or(*value),
        }
    });
    Ok(params.clamped())
}

pub fn load(path: &Path) -> Result<ConiferParams, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    parse(&text)
}

/// Writes beside the file first, so that a failure does not lose the old one.
pub fn save(params: &ConiferParams, path: &Path) -> io::Result<()> {
    let partial = path.with_extension("partial");
    fs::write(&partial, text(params))?;
    fs::rename(&partial, path)
}
