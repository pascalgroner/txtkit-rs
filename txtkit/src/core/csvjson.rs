//! JSON to CSV and back, with a choice of how nested objects and arrays are handled.

use std::collections::HashMap;

use super::csvtools::{Field, Format, Table};
use super::jsontools::{self, is_structure, looks_typed, Tree};

/// Most records one document may expand to.
const MAX_ROWS: usize = 1_000_000;

/// What happens to an array inside an object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arrays {
    /// Written as JSON text in one field.
    Json,
    /// The values in one field, separated by the given text.
    Join(String),
    /// One record per element; the other fields repeat. Several arrays multiply.
    Rows,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToCsv {
    /// Nested objects become columns named `outer.inner`; else they are JSON text in one field.
    pub flatten: bool,
    pub arrays: Arrays,
}

impl Default for ToCsv {
    fn default() -> Self {
        ToCsv { flatten: true, arrays: Arrays::Json }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToJson {
    /// Columns named `outer.inner` become nested objects.
    pub unflatten: bool,
    /// Fields holding this text become arrays (the whole column, as soon as one field holds it).
    pub split: Option<String>,
}

type Row = Vec<(String, Field)>;

/// A scalar as a field; strings that would read back as another type are quoted.
fn scalar(v: &Tree, f: Format) -> Field {
    match v {
        Tree::Null => Field::new(""),
        Tree::Bool(b) => Field::new(b.to_string()),
        Tree::Number(n) => Field::new(n.clone()),
        Tree::Str(s) => {
            let risky = s.is_empty() || looks_typed(s) || is_structure(s) || s.trim() != s || s.contains([f.delim, f.quote, '\n', '\r']);
            Field { text: s.clone(), quoted: risky }
        }
        other => Field { text: other.to_json(), quoted: false },
    }
}

fn join_name(prefix: &str, name: &str) -> String {
    if prefix.is_empty() { name.to_owned() } else { format!("{prefix}.{name}") }
}

/// The records one value makes under a column name.
fn cells(v: &Tree, key: &str, o: &ToCsv, f: Format) -> Result<Vec<Row>, String> {
    Ok(match v {
        Tree::Object(m) if o.flatten && !m.is_empty() => members(m, key, o, f)?,
        Tree::Array(a) => match &o.arrays {
            Arrays::Json => vec![vec![(key.to_owned(), Field::new(v.to_json()))]],
            Arrays::Join(sep) => {
                let parts: Vec<String> = a.iter().map(|e| if let Tree::Str(s) = e { s.clone() } else { scalar(e, f).text }).collect();
                vec![vec![(key.to_owned(), Field::new(parts.join(sep)))]]
            }
            Arrays::Rows if a.is_empty() => vec![vec![(key.to_owned(), Field::new(""))]],
            Arrays::Rows => {
                let mut rows = Vec::new();
                for e in a {
                    rows.extend(match e {
                        Tree::Object(m) if o.flatten && !m.is_empty() => members(m, key, o, f)?,
                        _ => vec![vec![(key.to_owned(), scalar(e, f))]],
                    });
                }
                rows
            }
        },
        Tree::Object(_) => vec![vec![(key.to_owned(), Field::new(v.to_json()))]],
        _ => vec![vec![(key.to_owned(), scalar(v, f))]],
    })
}

fn members(m: &[(String, Tree)], prefix: &str, o: &ToCsv, f: Format) -> Result<Vec<Row>, String> {
    let mut rows: Vec<Row> = vec![Vec::new()];
    for (name, value) in m {
        let parts = cells(value, &join_name(prefix, name), o, f)?;
        if rows.len().saturating_mul(parts.len()) > MAX_ROWS {
            return Err("The document makes more than a million records; choose another way to handle the arrays".into());
        }
        rows = rows.iter().flat_map(|r| parts.iter().map(move |p| r.iter().chain(p).cloned().collect())).collect();
    }
    Ok(rows)
}

/// An array of objects (or one object) as a table; columns are the names in order of first
/// appearance, null and missing values are empty.
pub fn to_table(text: &str, o: &ToCsv, f: Format) -> Result<Table, String> {
    let tree = jsontools::tree(text.trim().trim_end_matches(',')).map_err(|e| {
        let (line, col) = e.line_col(text);
        format!("Line {line}, column {col}: {}", e.what)
    })?;
    let items = match tree {
        Tree::Array(a) => a,
        obj @ Tree::Object(_) => vec![obj],
        _ => return Err("CSV needs an array of objects".into()),
    };
    let mut names: Vec<String> = Vec::new();
    let mut known: HashMap<String, usize> = HashMap::new();
    let mut records: Vec<Row> = Vec::new();
    for item in &items {
        let Tree::Object(m) = item else { return Err("CSV needs an array of objects".into()) };
        records.extend(members(m, "", o, f)?);
        if records.len() > MAX_ROWS {
            return Err("The document makes more than a million records".into());
        }
    }
    for r in &records {
        for (name, _) in r {
            known.entry(name.clone()).or_insert_with(|| {
                names.push(name.clone());
                names.len() - 1
            });
        }
    }
    if names.is_empty() {
        return Err("There are no names to make columns of".into());
    }
    let mut t = Table::default();
    t.rows.push(names.iter().map(|n| Field::new(n.clone())).collect());
    for r in records {
        let mut row = vec![Field::new(""); names.len()];
        for (name, field) in r {
            row[known[&name]] = field;
        }
        t.rows.push(row);
    }
    t.lines = (1..=t.rows.len()).collect();
    Ok(t)
}

/// The JSON text of one field: bare numbers, `true`, `false` and `null` keep their type, so do
/// objects and arrays; an empty bare field is null.
fn typed(f: &Field) -> String {
    if is_structure(&f.text) || (!f.quoted && looks_typed(&f.text)) {
        f.text.clone()
    } else if !f.quoted && f.text.is_empty() {
        "null".into()
    } else {
        jsontools::escape(&f.text)
    }
}

fn element(s: &str) -> String {
    if looks_typed(s) { s.to_owned() } else { jsontools::escape(s) }
}

enum Node {
    Leaf(String),
    Branch(Vec<(String, Node)>),
}

impl Node {
    fn json(&self) -> String {
        match self {
            Node::Leaf(s) => s.clone(),
            Node::Branch(m) => format!("{{{}}}", m.iter().map(|(k, v)| format!("{}:{}", jsontools::escape(k), v.json())).collect::<Vec<_>>().join(",")),
        }
    }
}

/// Put a value at a dotted path; false when the path runs into a value or a branch of the same name.
fn place(root: &mut Vec<(String, Node)>, path: &[&str], value: String) -> bool {
    let (head, rest) = (path[0], &path[1..]);
    let at = root.iter().position(|(k, _)| k == head);
    if rest.is_empty() {
        if at.is_some() {
            return false;
        }
        root.push((head.to_owned(), Node::Leaf(value)));
        return true;
    }
    match at {
        Some(i) => match &mut root[i].1 {
            Node::Branch(m) => place(m, rest, value),
            Node::Leaf(_) => false,
        },
        None => {
            root.push((head.to_owned(), Node::Branch(Vec::new())));
            match &mut root.last_mut().expect("just pushed").1 {
                Node::Branch(m) => place(m, rest, value),
                Node::Leaf(_) => false,
            }
        }
    }
}

/// A table with a header record as a formatted array of objects.
pub fn to_json(t: &Table, o: &ToJson) -> Result<String, String> {
    let names: Vec<&str> = t.rows.first().ok_or("There is no header line")?.iter().map(|f| f.text.as_str()).collect();
    let split_col: Vec<bool> = (0..names.len()).map(|c| o.split.as_deref().is_some_and(|s| !s.is_empty() && t.rows.iter().skip(1).any(|r| r.get(c).is_some_and(|f| f.text.contains(s) && !is_structure(&f.text))))).collect();
    let mut items = Vec::new();
    for (r, record) in t.rows.iter().enumerate().skip(1) {
        if record.len() > names.len() {
            return Err(format!("Line {} has more fields than the header", t.lines.get(r).copied().unwrap_or(r + 1)));
        }
        let mut root: Vec<(String, Node)> = Vec::new();
        for (c, name) in names.iter().enumerate() {
            let value = match record.get(c) {
                None => "null".to_owned(),
                Some(f) if split_col[c] && !is_structure(&f.text) && !(f.text.is_empty() && !f.quoted) => {
                    let sep = o.split.as_deref().unwrap_or_default();
                    format!("[{}]", f.text.split(sep).map(element).collect::<Vec<_>>().join(","))
                }
                Some(f) => typed(f),
            };
            let path: Vec<&str> = name.split('.').collect();
            let nested = o.unflatten && path.len() > 1 && path.iter().all(|p| !p.is_empty());
            if !(nested && place(&mut root, &path, value.clone())) {
                // A plain name, or a path that clashes with another column: keep the name as written.
                root.push(((*name).to_owned(), Node::Leaf(value)));
            }
        }
        items.push(Node::Branch(root).json());
    }
    jsontools::format(&format!("[{}]", items.join(","))).map_err(|e| e.what.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::csvtools::{self, write};

    const C: Format = Format { delim: ',', quote: '"' };

    fn csv(json: &str, o: &ToCsv) -> String {
        write(&to_table(json, o, C).unwrap(), C)
    }

    fn back(csv: &str, o: &ToJson) -> String {
        jsontools::minify(&to_json(&csvtools::parse(csv, C).unwrap(), o).unwrap()).unwrap()
    }

    #[test]
    fn plain_values_round_trip_with_their_types() {
        let src = r#"[{"id":1,"name":"a,b","s":"007","t":"true","n":null},{"id":2,"name":"x\n\"y\"","e":""}]"#;
        let c = csv(src, &ToCsv::default());
        assert!(c.starts_with("id,name,s,t,n,e\n1,\"a,b\",007,\"true\",,\n"), "{c}");
        assert_eq!(back(&c, &ToJson::default()), r#"[{"id":1,"name":"a,b","s":"007","t":"true","n":null,"e":null},{"id":2,"name":"x\n\"y\"","s":null,"t":null,"n":null,"e":""}]"#);
    }

    #[test]
    fn nested_objects_become_dotted_columns_and_back() {
        let src = r#"[{"id":1,"a":{"b":1,"c":{"d":"x"}}},{"id":2,"a":{"b":2}}]"#;
        let c = csv(src, &ToCsv::default());
        assert_eq!(c, "id,a.b,a.c.d\n1,1,x\n2,2,");
        assert_eq!(back(&c, &ToJson { unflatten: true, split: None }), r#"[{"id":1,"a":{"b":1,"c":{"d":"x"}}},{"id":2,"a":{"b":2,"c":{"d":null}}}]"#);
        assert_eq!(back(&c, &ToJson::default()), r#"[{"id":1,"a.b":1,"a.c.d":"x"},{"id":2,"a.b":2,"a.c.d":null}]"#);
        // Not flattened: the object is JSON text in one field.
        assert_eq!(csv(src, &ToCsv { flatten: false, arrays: Arrays::Json }).lines().nth(1).unwrap(), r#"1,"{""b"":1,""c"":{""d"":""x""}}""#);
    }

    #[test]
    fn arrays_as_json_one_value_list_or_records() {
        let src = r#"[{"id":1,"tags":["a","b"],"items":[{"sku":"x","n":1},{"sku":"y","n":2}]},{"id":2,"tags":[],"items":[]}]"#;
        let json = csv(src, &ToCsv::default());
        assert_eq!(json.lines().nth(1).unwrap(), r#"1,"[""a"",""b""]","[{""sku"":""x"",""n"":1},{""sku"":""y"",""n"":2}]""#);
        let joined = csv(src, &ToCsv { flatten: true, arrays: Arrays::Join("|".into()) });
        assert_eq!(joined.lines().nth(1).unwrap().split(',').next(), Some("1"));
        assert!(joined.contains("1,a|b,"), "{joined}");
        let rows = csv(r#"[{"id":1,"tags":["a","b"],"items":[{"sku":"x"},{"sku":"y"}]},{"id":2,"tags":[]}]"#, &ToCsv { flatten: true, arrays: Arrays::Rows });
        assert_eq!(rows, "id,tags,items.sku\n1,a,x\n1,a,y\n1,b,x\n1,b,y\n2,,");
    }

    #[test]
    fn value_lists_split_into_arrays() {
        let c = "id,tags\n1,a|b\n2,c\n3,";
        assert_eq!(back(c, &ToJson { unflatten: false, split: Some("|".into()) }), r#"[{"id":1,"tags":["a","b"]},{"id":2,"tags":["c"]},{"id":3,"tags":null}]"#);
        assert_eq!(back(c, &ToJson::default()), r#"[{"id":1,"tags":"a|b"},{"id":2,"tags":"c"},{"id":3,"tags":null}]"#);
        assert_eq!(back("n\n1|2|x", &ToJson { unflatten: false, split: Some("|".into()) }), r#"[{"n":[1,2,"x"]}]"#);
    }

    #[test]
    fn clashing_paths_keep_their_names() {
        assert_eq!(back("a,a.b\n1,2", &ToJson { unflatten: true, split: None }), r#"[{"a":1,"a.b":2}]"#);
    }

    #[test]
    fn errors() {
        assert!(to_table("[1]", &ToCsv::default(), C).is_err());
        assert!(to_table("[{\"a\":", &ToCsv::default(), C).unwrap_err().contains("column"));
        assert!(to_table("[{}]", &ToCsv::default(), C).is_err());
        assert!(to_json(&csvtools::parse("a\n1,2", C).unwrap(), &ToJson::default()).unwrap_err().contains("Line 2"));
    }
}
