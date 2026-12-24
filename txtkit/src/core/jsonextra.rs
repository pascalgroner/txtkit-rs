//! More JSON tools: commands that keep JSON Lines files one record per line, decoding of a value
//! (token with three parts, Unix time) and a check against a JSON Schema. No UI code.

use super::base64;
use super::jsontools::{self, Error, Tree};
use regex::Regex;

// ---- JSON Lines ----

/// Apply `f` to every record of a JSON Lines text; empty lines stay empty. An error carries its
/// place in the whole text.
pub fn each_line(text: &str, f: impl Fn(&str) -> Result<String, Error>) -> Result<String, Error> {
    let mut at = 0;
    let mut out = Vec::new();
    for line in text.split('\n') {
        let (body, tail) = match line.strip_suffix('\r') {
            Some(b) => (b, "\r"),
            None => (line, ""),
        };
        if body.trim().is_empty() {
            out.push(line.to_owned());
        } else {
            out.push(format!("{}{tail}", f(body).map_err(|e| Error { at: at + e.at, ..e })?));
        }
        at += line.len() + 1;
    }
    Ok(out.join("\n"))
}

// ---- decoding ----

/// Days since 1970-01-01 to year, month, day (proleptic Gregorian calendar).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Unix time in seconds as `2024-05-17 08:30:00 UTC`.
pub fn utc(seconds: i64) -> String {
    let (y, m, d) = civil(seconds.div_euclid(86_400));
    let s = seconds.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", s / 3600, s / 60 % 60, s % 60)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Unix time in seconds of `2024-05-17`, `2024-05-17 08:30[:00]` (also with `T`, `Z` or `UTC`), read as UTC.
pub fn parse_time(text: &str) -> Option<i64> {
    let t = text.trim().trim_matches('"').trim_end_matches("UTC").trim().trim_end_matches('Z');
    let (date, time) = t.split_once([' ', 'T']).map_or((t, ""), |(d, r)| (d, r.trim()));
    let mut d = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    if d.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&day) || !(1970..=2200).contains(&y) {
        return None;
    }
    let mut hms = [0_i64; 3];
    if !time.is_empty() {
        let parts: Vec<&str> = time.split(':').collect();
        if parts.len() < 2 || parts.len() > 3 {
            return None;
        }
        for (i, p) in parts.iter().enumerate() {
            hms[i] = p.split('.').next()?.parse().ok().filter(|v| (0..60).contains(v) || (i == 0 && (0..24).contains(v)))?;
        }
        if hms[0] > 23 {
            return None;
        }
    }
    Some(days_from_civil(y, m, day) * 86_400 + hms[0] * 3600 + hms[1] * 60 + hms[2])
}

fn base64url(data: &[u8]) -> String {
    super::base64::encode(data).trim_end_matches('=').replace('+', "-").replace('/', "_")
}

/// A date and time as Unix seconds, or a JSON object as an unsigned token (header, payload, no signature).
pub fn encode_value(text: &str) -> Result<String, String> {
    let t = text.trim();
    if let Some(secs) = parse_time(t) {
        return Ok(secs.to_string());
    }
    if t.starts_with('{') && t.ends_with('}') {
        let payload: String = t.split_whitespace().collect::<Vec<_>>().join("");
        return Ok(format!("{}.{}.", base64url(br#"{"alg":"none","typ":"JWT"}"#), base64url(payload.as_bytes())));
    }
    Err("Select a date and time such as 2024-05-17 08:30:00, or a JSON object".into())
}

/// A Unix time in seconds (up to 11 digits) or milliseconds (12 to 14 digits), between 1970 and 2200.
pub fn unix_time(token: &str) -> Option<String> {
    let t = token.trim();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) || t.len() > 14 || t.len() < 9 {
        return None;
    }
    let n: i64 = t.parse().ok()?;
    let (seconds, unit) = if t.len() >= 12 { (n / 1000, "milliseconds") } else { (n, "seconds") };
    (0..7_258_118_400).contains(&seconds).then(|| format!("{} (Unix time in {unit})", utc(seconds)))
}

/// A token with three Base64 parts (header, payload, signature) as text: both parts as JSON, the
/// times among the claims written out. The signature is not checked.
pub fn jwt(token: &str) -> Result<String, String> {
    let parts: Vec<&str> = token.trim().split('.').collect();
    if parts.len() != 3 || parts.iter().take(2).any(|p| p.is_empty()) {
        return Err("This is not a token with three parts".into());
    }
    let part = |p: &str, what: &str| -> Result<String, String> {
        let mut s = p.replace('-', "+").replace('_', "/");
        while !s.len().is_multiple_of(4) {
            s.push('=');
        }
        let bytes = base64::decode(&s).ok_or(format!("The {what} is not Base64"))?;
        let text = String::from_utf8(bytes).map_err(|_| format!("The {what} is not text"))?;
        jsontools::format(&text).map_err(|_| format!("The {what} is not JSON"))
    };
    let (header, payload) = (part(parts[0], "header")?, part(parts[1], "payload")?);
    let mut times = Vec::new();
    if let Ok(Tree::Object(fields)) = jsontools::tree(&payload) {
        for (name, v) in fields {
            if let (true, Tree::Number(n)) = (matches!(name.as_str(), "exp" | "iat" | "nbf" | "auth_time"), &v) {
                if let Ok(s) = n.parse::<i64>() {
                    times.push(format!("{name}: {}", utc(s)));
                }
            }
        }
    }
    let mut out = format!("// header\n{header}\n// payload\n{payload}\n");
    if !times.is_empty() {
        out.push_str(&format!("// times\n{}\n", times.join("\n")));
    }
    out.push_str("// the signature is not checked\n");
    Ok(out)
}

/// What a value stands for. `Time` is short enough for the status line, `Text` opens in a tab.
#[derive(Debug, PartialEq, Eq)]
pub enum Decoded {
    Time(String),
    Text(String),
}

pub fn decode(token: &str) -> Result<Decoded, String> {
    let t = token.trim().trim_matches('"');
    if let Some(time) = unix_time(t) {
        return Ok(Decoded::Time(time));
    }
    if t.matches('.').count() == 2 {
        return jwt(t).map(Decoded::Text);
    }
    Err("Put the cursor in a token with three parts or in a Unix time, or select it".into())
}

/// The string or number around byte offset `at` of a line, or the nearest bare word.
pub fn token_at(line: &str, at: usize) -> Option<&str> {
    let at = at.min(line.len());
    let is_word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+' | '/' | '=');
    let start = line[..at].rfind(|c: char| !is_word(c)).map_or(0, |i| i + line[i..].chars().next().map_or(1, char::len_utf8));
    let end = line[at..].find(|c: char| !is_word(c)).map_or(line.len(), |i| at + i);
    (start < end).then(|| &line[start..end])
}

// ---- schema ----

fn type_of(v: &Tree) -> &'static str {
    match v {
        Tree::Null => "null",
        Tree::Bool(_) => "boolean",
        Tree::Number(n) if n.contains(['.', 'e', 'E']) && n.parse::<f64>().is_ok_and(|f| f.fract() != 0.0) => "number",
        Tree::Number(_) => "integer",
        Tree::Str(_) => "string",
        Tree::Array(_) => "array",
        Tree::Object(_) => "object",
    }
}

fn is_type(v: &Tree, name: &str) -> bool {
    let t = type_of(v);
    t == name || (name == "number" && t == "integer")
}

fn get<'a>(o: &'a [(String, Tree)], key: &str) -> Option<&'a Tree> {
    o.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn num(v: &Tree) -> Option<f64> {
    match v {
        Tree::Number(n) => n.parse().ok(),
        _ => None,
    }
}

fn same(a: &Tree, b: &Tree) -> bool {
    match (a, b) {
        (Tree::Number(x), Tree::Number(y)) => x.parse::<f64>().ok() == y.parse::<f64>().ok(),
        (Tree::Object(x), Tree::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| get(y, k).is_some_and(|w| same(v, w))),
        (Tree::Array(x), Tree::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        _ => a == b,
    }
}

struct Checker<'a> {
    root: &'a Tree,
    problems: Vec<String>,
}

const MAX_PROBLEMS: usize = 500;

impl Checker<'_> {
    fn reference(&self, r: &str) -> Option<&Tree> {
        let mut at = self.root;
        for part in r.strip_prefix('#')?.split('/').filter(|p| !p.is_empty()) {
            let key = part.replace("~1", "/").replace("~0", "~");
            at = match at {
                Tree::Object(o) => get(o, &key)?,
                Tree::Array(a) => a.get(key.parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        Some(at)
    }

    fn fail(&mut self, path: &str, what: String) {
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(format!("{path}: {what}"));
        }
    }

    /// Does `v` pass `schema` (no messages)?
    fn passes(&self, schema: &Tree, v: &Tree, depth: usize) -> bool {
        let mut c = Checker { root: self.root, problems: Vec::new() };
        c.check(schema, v, "$", depth);
        c.problems.is_empty()
    }

    fn check(&mut self, schema: &Tree, v: &Tree, path: &str, depth: usize) {
        let s = match schema {
            Tree::Bool(true) => return,
            Tree::Bool(false) => return self.fail(path, "no value is allowed here".into()),
            Tree::Object(s) => s,
            _ => return,
        };
        if depth > 64 {
            return self.fail(path, "the schema nests too deeply".into());
        }
        if let Some(Tree::Str(r)) = get(s, "$ref") {
            match self.reference(r) {
                Some(target) => {
                    let target = target.clone();
                    self.check(&target, v, path, depth + 1);
                }
                None => self.fail(path, format!("the reference {r} cannot be resolved (only # references)")),
            }
        }
        match get(s, "type") {
            Some(Tree::Str(t)) if !is_type(v, t) => return self.fail(path, format!("expected {t}, found {}", type_of(v))),
            Some(Tree::Array(ts)) if !ts.iter().any(|t| matches!(t, Tree::Str(n) if is_type(v, n))) => {
                let names: Vec<String> = ts.iter().filter_map(|t| if let Tree::Str(n) = t { Some(n.clone()) } else { None }).collect();
                return self.fail(path, format!("expected {}, found {}", names.join(" or "), type_of(v)));
            }
            _ => {}
        }
        if let Some(Tree::Array(options)) = get(s, "enum") {
            if !options.iter().any(|o| same(o, v)) {
                self.fail(path, format!("{} is not one of the allowed values", v.to_json()));
            }
        }
        if let Some(c) = get(s, "const") {
            if !same(c, v) {
                self.fail(path, format!("the value must be {}", c.to_json()));
            }
        }
        if let (Some(n), true) = (num(v), matches!(v, Tree::Number(_))) {
            let limit = |key: &str| get(s, key).and_then(num);
            if let Some(m) = limit("minimum").filter(|m| n < *m) {
                self.fail(path, format!("{n} is below the minimum {m}"));
            }
            if let Some(m) = limit("maximum").filter(|m| n > *m) {
                self.fail(path, format!("{n} is above the maximum {m}"));
            }
            if let Some(m) = limit("exclusiveMinimum").filter(|m| n <= *m) {
                self.fail(path, format!("{n} must be above {m}"));
            }
            if let Some(m) = limit("exclusiveMaximum").filter(|m| n >= *m) {
                self.fail(path, format!("{n} must be below {m}"));
            }
            if let Some(m) = limit("multipleOf").filter(|m| *m > 0.0 && ((n / m) - (n / m).round()).abs() > 1e-9) {
                self.fail(path, format!("{n} is not a multiple of {m}"));
            }
        }
        if let Tree::Str(text) = v {
            let len = text.chars().count() as f64;
            if let Some(m) = get(s, "minLength").and_then(num).filter(|m| len < *m) {
                self.fail(path, format!("shorter than {m} characters"));
            }
            if let Some(m) = get(s, "maxLength").and_then(num).filter(|m| len > *m) {
                self.fail(path, format!("longer than {m} characters"));
            }
            if let Some(Tree::Str(p)) = get(s, "pattern") {
                match Regex::new(p) {
                    Ok(re) if !re.is_match(text) => self.fail(path, format!("does not match the pattern {p}")),
                    Err(_) => self.fail(path, format!("the pattern {p} cannot be used")),
                    _ => {}
                }
            }
        }
        if let Tree::Array(items) = v {
            let n = items.len() as f64;
            if let Some(m) = get(s, "minItems").and_then(num).filter(|m| n < *m) {
                self.fail(path, format!("fewer than {m} items"));
            }
            if let Some(m) = get(s, "maxItems").and_then(num).filter(|m| n > *m) {
                self.fail(path, format!("more than {m} items"));
            }
            if matches!(get(s, "uniqueItems"), Some(Tree::Bool(true))) && items.iter().enumerate().any(|(i, a)| items[..i].iter().any(|b| same(a, b))) {
                self.fail(path, "the items are not all different".into());
            }
            match get(s, "items") {
                Some(one @ (Tree::Object(_) | Tree::Bool(_))) => {
                    for (i, item) in items.iter().enumerate() {
                        self.check(one, item, &format!("{path}[{i}]"), depth + 1);
                    }
                }
                Some(Tree::Array(each)) => {
                    for (i, (sub, item)) in each.iter().zip(items).enumerate() {
                        self.check(sub, item, &format!("{path}[{i}]"), depth + 1);
                    }
                }
                _ => {}
            }
        }
        if let Tree::Object(fields) = v {
            if let Some(Tree::Array(req)) = get(s, "required") {
                for r in req {
                    if let Tree::Str(name) = r {
                        if get(fields, name).is_none() {
                            self.fail(path, format!("the name {name} is missing"));
                        }
                    }
                }
            }
            let props = match get(s, "properties") {
                Some(Tree::Object(p)) => p.as_slice(),
                _ => &[],
            };
            let patterns: Vec<(Regex, &Tree)> = match get(s, "patternProperties") {
                Some(Tree::Object(p)) => p.iter().filter_map(|(k, v)| Regex::new(k).ok().map(|r| (r, v))).collect(),
                _ => Vec::new(),
            };
            for (name, value) in fields {
                let here = format!("{path}.{name}");
                let mut known = false;
                if let Some(sub) = get(props, name) {
                    known = true;
                    self.check(sub, value, &here, depth + 1);
                }
                for (re, sub) in &patterns {
                    if re.is_match(name) {
                        known = true;
                        self.check(sub, value, &here, depth + 1);
                    }
                }
                if !known {
                    match get(s, "additionalProperties") {
                        Some(Tree::Bool(false)) => self.fail(&here, "this name is not allowed".into()),
                        Some(extra @ Tree::Object(_)) => self.check(extra, value, &here, depth + 1),
                        _ => {}
                    }
                }
            }
            let n = fields.len() as f64;
            if let Some(m) = get(s, "minProperties").and_then(num).filter(|m| n < *m) {
                self.fail(path, format!("fewer than {m} names"));
            }
            if let Some(m) = get(s, "maxProperties").and_then(num).filter(|m| n > *m) {
                self.fail(path, format!("more than {m} names"));
            }
        }
        if let Some(Tree::Array(all)) = get(s, "allOf") {
            for sub in all {
                self.check(sub, v, path, depth + 1);
            }
        }
        if let Some(Tree::Array(any)) = get(s, "anyOf") {
            if !any.iter().any(|sub| self.passes(sub, v, depth + 1)) {
                self.fail(path, "none of the alternatives in anyOf fits".into());
            }
        }
        if let Some(Tree::Array(one)) = get(s, "oneOf") {
            let n = one.iter().filter(|sub| self.passes(sub, v, depth + 1)).count();
            if n != 1 {
                self.fail(path, format!("{n} of the alternatives in oneOf fit, exactly one must"));
            }
        }
        if let Some(sub) = get(s, "not") {
            if self.passes(sub, v, depth + 1) {
                self.fail(path, "the value must not fit the schema in not".into());
            }
        }
    }
}

/// The problems of `doc` against `schema`, each as `path: what` (at most 500). Supported:
/// type, enum, const, number limits, string length and pattern, items, required, properties,
/// patternProperties, additionalProperties, uniqueItems, allOf, anyOf, oneOf, not and `#` references.
pub fn schema_problems(schema: &Tree, doc: &Tree) -> Vec<String> {
    let mut c = Checker { root: schema, problems: Vec::new() };
    c.check(schema, doc, "$", 0);
    c.problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_lines_stay_one_record_per_line() {
        let out = each_line("{ \"a\" : 1 }\r\n\n{\"b\":[1, 2]}", jsontools::minify).unwrap();
        assert_eq!(out, "{\"a\":1}\r\n\n{\"b\":[1,2]}");
        let e = each_line("{\"a\":1}\n{\"b\":}", jsontools::minify).unwrap_err();
        assert_eq!(e.at, 13, "the place counts from the start of the whole text");
    }

    #[test]
    fn unix_times_in_seconds_and_milliseconds() {
        assert_eq!(utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc(1_715_934_600), "2024-05-17 08:30:00 UTC");
        assert!(unix_time("1715934600").unwrap().starts_with("2024-05-17 08:30:00 UTC"));
        assert!(unix_time("1715934600123").unwrap().contains("milliseconds"));
        assert_eq!(unix_time("12345"), None);
        assert_eq!(unix_time("17159346x0"), None);
    }

    #[test]
    fn a_token_with_three_parts_shows_header_payload_and_times() {
        let t = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjMiLCJleHAiOjE3MTU5MzQ2MDB9.sig";
        let text = jwt(t).unwrap();
        assert!(text.contains("\"alg\": \"HS256\"") && text.contains("\"sub\": \"123\""), "{text}");
        assert!(text.contains("exp: 2024-05-17 08:30:00 UTC"));
        assert!(jwt("a.b").is_err() && jwt("!!.!!.x").is_err());
        assert!(matches!(decode(&format!("\"{t}\"")), Ok(Decoded::Text(_))));
        assert!(matches!(decode("1715934600"), Ok(Decoded::Time(_))));
        assert!(decode("hello").is_err());
    }

    #[test]
    fn the_token_around_the_cursor() {
        let line = "  \"exp\": 1715934600,";
        assert_eq!(token_at(line, 12), Some("1715934600"));
        assert_eq!(token_at("\"a.b.c\"", 3), Some("a.b.c"));
    }

    fn problems(schema: &str, doc: &str) -> Vec<String> {
        schema_problems(&jsontools::tree(schema).unwrap(), &jsontools::tree(doc).unwrap())
    }

    #[test]
    fn schema_types_required_names_and_limits() {
        let schema = r#"{"type":"object","required":["id","name"],"additionalProperties":false,
            "properties":{"id":{"type":"integer","minimum":1},"name":{"type":"string","minLength":2,"pattern":"^[A-Z]"},
            "tags":{"type":"array","items":{"type":"string"},"uniqueItems":true,"maxItems":2}}}"#;
        assert!(problems(schema, r#"{"id":1,"name":"Ann","tags":["a","b"]}"#).is_empty());
        let p = problems(schema, r#"{"id":0,"name":"a","tags":["a","a",3],"x":1}"#);
        assert!(p.iter().any(|m| m.starts_with("$.id") && m.contains("minimum")), "{p:?}");
        assert!(p.iter().any(|m| m.starts_with("$.name") && m.contains("shorter")));
        assert!(p.iter().any(|m| m.starts_with("$.name") && m.contains("pattern")));
        assert!(p.iter().any(|m| m.starts_with("$.tags[2]") && m.contains("expected string")));
        assert!(p.iter().any(|m| m.starts_with("$.tags:") && m.contains("more than")));
        assert!(p.iter().any(|m| m.starts_with("$.x") && m.contains("not allowed")));
        assert_eq!(problems(schema, r#"{"id":"1"}"#).len(), 2, "wrong type stops the checks of that value; name is missing");
    }

    #[test]
    fn schema_references_and_alternatives() {
        let schema = r##"{"definitions":{"n":{"type":"number"}},"properties":{"a":{"$ref":"#/definitions/n"},
            "b":{"oneOf":[{"type":"string"},{"type":"integer"}]},"c":{"enum":["x",2]},"d":{"not":{"type":"null"}}}}"##;
        assert!(problems(schema, r#"{"a":1.5,"b":"s","c":2.0,"d":1}"#).is_empty());
        let p = problems(schema, r#"{"a":"x","b":true,"c":"y","d":null}"#);
        assert_eq!(p.len(), 4, "{p:?}");
        assert!(problems(r##"{"$ref":"#/nowhere"}"##, "1")[0].contains("cannot be resolved"));
    }
}
