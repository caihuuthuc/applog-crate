use std::fmt::{Display, Write};

use serde::Serialize;

/// Text as a JSON string that never spans more than one line.
pub fn quote(text: &str) -> String {
    json(text)
}

/// `value.to_string()`, but without a panic when `value` fails to format.
pub fn text(value: impl Display) -> String {
    let mut text = String::new();
    if write!(text, "{value}").is_err() {
        text.push_str("<display error>");
    }
    text
}

/// A single value: bare when it is a JSON number or boolean, quoted otherwise.
#[allow(non_snake_case)]
pub fn P1(value: impl Display) -> String {
    let text = text(value);
    let is_number =
        text.trim() == text && serde_json::from_str::<serde_json::Number>(&text).is_ok();
    if is_number || text == "true" || text == "false" {
        text
    } else {
        quote(&text)
    }
}

/// A key and a value as a JSON object of its own.
#[allow(non_snake_case)]
pub fn P2(key: impl Display, value: impl Serialize) -> String {
    format!("{{{}:{}}}", quote(&text(key)), json(value))
}

/// A tag: an ASCII capital letter, then capital letters, digits and `_`.
pub const fn valid_tag(tag: &str) -> bool {
    let bytes = tag.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_uppercase() {
        return false;
    }
    let mut i = 1;
    while i < bytes.len() {
        if !(bytes[i].is_ascii_uppercase() || bytes[i].is_ascii_digit() || bytes[i] == b'_') {
            return false;
        }
        i += 1;
    }
    true
}

/// An id: ASCII digits only, not all zeros, so that the log line shows it as in the source.
pub const fn valid_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut nonzero = false;
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            return false;
        }
        nonzero |= bytes[i] != b'0';
        i += 1;
    }
    nonzero
}

fn json(value: impl Serialize) -> String {
    match serde_json::to_string(&value) {
        // `RawValue` is copied with its line breaks, which JSON allows only between tokens.
        // serde_json leaves the others as they are, but some tools read them as line breaks.
        Ok(text) => text
            .replace(['\n', '\r'], " ")
            .replace('\u{85}', "\\u0085")
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029"),
        Err(error) => quote(&format!("<serialize error: {error}>")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::ser::{Error, Serialize, SerializeStruct, Serializer};

    struct S;
    impl Serialize for S {
        fn serialize<Z: Serializer>(&self, serializer: Z) -> Result<Z::Ok, Z::Error> {
            let mut s = serializer.serialize_struct("S", 2)?;
            s.serialize_field("z", &1)?;
            s.serialize_field("a", &2)?;
            s.end()
        }
    }

    struct Bad;
    impl Serialize for Bad {
        fn serialize<Z: Serializer>(&self, _: Z) -> Result<Z::Ok, Z::Error> {
            Err(Z::Error::custom("boom"))
        }
    }

    #[test]
    fn quote_is_a_one_line_json_string() {
        assert_eq!(quote("café"), r#""café""#);
        assert_eq!(quote(""), r#""""#);
        assert_eq!(quote("a\n\"b\"\\\u{1b}"), r#""a\n\"b\"\\\u001b""#);
        assert_eq!(
            quote("a\u{85}b\u{2028}c\u{2029}"),
            r#""a\u0085b\u2028c\u2029""#
        );
    }

    #[test]
    fn p1_leaves_numbers_and_bools_bare() {
        for bare in ["3", "-1.5", "1e3", "true", "false"] {
            assert_eq!(P1(bare), bare);
        }
        for text in ["retry later", "", " 3", "007", "+3", "NaN", "null", "[1]"] {
            assert_eq!(P1(text), quote(text));
        }
        assert_eq!(P1(3), "3");
    }

    #[test]
    fn p2_is_a_single_key_object() {
        assert_eq!(P2("order_id", 981), r#"{"order_id":981}"#);
        assert_eq!(P2("items", vec!["A1", "B2"]), r#"{"items":["A1","B2"]}"#);
        assert_eq!(P2("a \"b", None::<i32>), r#"{"a \"b":null}"#);
        assert_eq!(P2("s", "x\u{2028}"), r#"{"s":"x\u2028"}"#);
        assert_eq!(P2("s", S), r#"{"s":{"z":1,"a":2}}"#);
        assert_eq!(P2("k", Bad), r#"{"k":"<serialize error: boom>"}"#);
    }

    #[test]
    fn tag_characters() {
        assert!(valid_tag("PAY") && valid_tag("A") && valid_tag("DB_2"));
        for bad in ["", "pay", "Pay", "_PAY", "2PAY", "PA-Y", "r#PAY", "É"] {
            assert!(!valid_tag(bad), "{bad}");
        }
    }

    #[test]
    fn number_characters() {
        assert!(valid_number("12") && valid_number("005") && valid_number("1"));
        for bad in ["", "0", "000", "-5", "0x1F", "1_000", "5u8", "\"5\"", "1.0"] {
            assert!(!valid_number(bad), "{bad}");
        }
    }

    #[test]
    fn raw_json_stays_on_one_line() {
        let raw = serde_json::value::RawValue::from_string("{\r\n \"a\": 1\n}".into()).unwrap();
        assert_eq!(P2("body", raw), r#"{"body":{   "a": 1 }}"#);
    }

    #[test]
    fn failing_display_does_not_panic() {
        struct Broken;
        impl Display for Broken {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("half")?;
                Err(std::fmt::Error)
            }
        }
        assert_eq!(P1(Broken), r#""half<display error>""#);
        assert_eq!(P2(Broken, 1), r#"{"half<display error>":1}"#);
    }
}
