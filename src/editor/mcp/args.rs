//! The arguments of a call, and the values that are read and written by their keys.

use crate::trees::params::Field;
use glam::Vec2;
use serde_json::{json, Map, Value};

/// An object of JSON that a tool was given.
#[derive(Clone, Copy)]
pub struct Args<'a>(&'a Map<String, Value>);

impl<'a> Args<'a> {
    pub fn new(value: &'a Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or("The arguments are not an object.")?;
        Ok(Self(object))
    }

    /// A value that is given, and is not null.
    pub fn get(self, key: &str) -> Option<&'a Value> {
        self.0.get(key).filter(|value| !value.is_null())
    }

    /// Whether the key is given, even as null, which takes something away.
    pub fn has(self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// Refuses a key that the tool does not know, which would otherwise be a change that
    /// the client believes it made.
    pub fn only(self, known: &[&str]) -> Result<(), String> {
        match self.0.keys().find(|key| !known.contains(&key.as_str())) {
            Some(key) if known.is_empty() => Err(format!(
                "`{key}` is not an argument here: this tool takes none."
            )),
            Some(key) => Err(format!(
                "`{key}` is not an argument here. Those that are: {}.",
                known.join(", ")
            )),
            None => Ok(()),
        }
    }

    fn read<T>(
        self,
        key: &str,
        kind: &str,
        read: impl FnOnce(&'a Value) -> Option<T>,
    ) -> Result<Option<T>, String> {
        let Some(value) = self.get(key) else {
            return Ok(None);
        };
        match read(value) {
            Some(value) => Ok(Some(value)),
            None => Err(format!("`{key}` must be {kind}.")),
        }
    }

    pub fn text(self, key: &str) -> Result<Option<&'a str>, String> {
        self.read(key, "a text", Value::as_str)
    }

    /// A text that must be there.
    pub fn name(self, key: &str) -> Result<&'a str, String> {
        self.text(key)?
            .ok_or_else(|| format!("`{key}` is missing."))
    }

    pub fn number(self, key: &str) -> Result<Option<f32>, String> {
        self.read(key, "a number", number)
    }

    /// A number brought into a range, or `default`.
    pub fn within(self, key: &str, [min, max]: [f32; 2], default: f32) -> Result<f32, String> {
        Ok(self.number(key)?.unwrap_or(default).clamp(min, max))
    }

    pub fn count(self, key: &str) -> Result<Option<u32>, String> {
        self.read(key, "a whole number, 0 or more", |value| {
            u32::try_from(value.as_u64()?).ok()
        })
    }

    pub fn flag(self, key: &str) -> Result<Option<bool>, String> {
        self.read(key, "true or false", Value::as_bool)
    }

    pub fn object(self, key: &str) -> Result<Option<Args<'a>>, String> {
        self.read(key, "an object", |value| value.as_object().map(Args))
    }

    /// The entries of an object.
    pub fn entries(self) -> impl Iterator<Item = (&'a String, &'a Value)> {
        self.0.iter()
    }

    /// A list, which is empty if it is not given.
    pub fn list(self, key: &str) -> Result<&'a [Value], String> {
        let list = self.read(key, "a list", |value| value.as_array())?;
        Ok(list.map_or(&[], Vec::as_slice))
    }

    pub fn color(self, key: &str) -> Result<Option<[f32; 3]>, String> {
        self.read(
            key,
            "three numbers from 0 to 1, red, green and blue",
            |value| {
                let list = value.as_array().filter(|list| list.len() == 3)?;
                let mut color = [0.0; 3];
                for (out, value) in color.iter_mut().zip(list) {
                    *out = number(value)?.clamp(0.0, 1.0);
                }
                Some(color)
            },
        )
    }

    /// Points of the map, as a list of `[x, z]` in metres.
    pub fn points(self, key: &str) -> Result<Vec<Vec2>, String> {
        let point = |value: &Value| match value.as_array()?.as_slice() {
            [x, z] => Some(Vec2::new(number(x)?, number(z)?)),
            _ => None,
        };
        self.list(key)?
            .iter()
            .map(|value| {
                point(value).ok_or_else(|| format!("`{key}` must be a list of [x, z] in metres."))
            })
            .collect()
    }
}

/// A finite number.
pub fn number(value: &Value) -> Option<f32> {
    let number = value.as_f64()? as f32;
    number.is_finite().then_some(number)
}

/// A number as JSON, without the digits that its form of four bytes adds.
pub fn rounded(value: f32) -> Value {
    json!((f64::from(value) * 1e5).round() / 1e5)
}

/// Sets the values that are given among those that a type visits.
pub struct Setter<'a> {
    given: Args<'a>,
    /// Those that no value has taken yet.
    left: Vec<&'a str>,
    wrong: Option<String>,
}

impl<'a> Setter<'a> {
    pub fn new(given: Args<'a>) -> Self {
        Self {
            given,
            left: given.entries().map(|(key, _)| key.as_str()).collect(),
            wrong: None,
        }
    }

    pub fn field(&mut self, key: &str, field: Field) {
        let Some(value) = self.given.get(key) else {
            return;
        };
        self.left.retain(|left| *left != key);
        let read = value
            .as_f64()
            .or_else(|| value.as_bool().map(|flag| f64::from(u8::from(flag))))
            .filter(|number| number.is_finite());
        let Some(read) = read else {
            self.wrong = Some(format!("`{key}` must be a number."));
            return;
        };
        match field {
            Field::Number(out, min, max) => *out = (read as f32).clamp(min, max),
            Field::Count(out, min, max) => {
                *out = (read.round() as u32).clamp(min, max);
            }
        }
    }

    pub fn finish(self) -> Result<(), String> {
        if let Some(wrong) = self.wrong {
            return Err(wrong);
        }
        match self.left.first() {
            Some(key) => Err(format!("There is no value named `{key}` here.")),
            None => Ok(()),
        }
    }
}

/// One value with its range, as a client reads it.
pub fn described(field: Field) -> Value {
    match field {
        Field::Number(value, min, max) => {
            json!({ "value": rounded(*value), "range": [rounded(min), rounded(max)] })
        }
        Field::Count(value, min, max) => json!({ "value": *value, "range": [min, max] }),
    }
}
